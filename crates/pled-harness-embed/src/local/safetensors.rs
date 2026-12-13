//! Minimal reader of the safetensors container: one two-dimensional F32 or F16 tensor into
//! `Vec<f32>`. The format is an 8-byte little-endian header length, a JSON header (tensor
//! name -> dtype, shape, byte range in the data section) and the raw data. Every length and
//! offset from the file is checked against the file size and a memory cap before use.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

use super::LocalError;

/// Largest JSON header accepted.
const MAX_HEADER_BYTES: u64 = 1024 * 1024;
/// Largest table loaded: 64 Mi elements = 256 MiB of `f32`.
pub(crate) const MAX_ELEMENTS: usize = 64 * 1024 * 1024;

pub(crate) struct Matrix {
    pub rows: usize,
    pub cols: usize,
    /// Row-major, `rows * cols` long.
    pub data: Vec<f32>,
}

fn bad(what: impl Into<String>) -> LocalError {
    LocalError::Model(format!("safetensors: {}", what.into()))
}

/// IEEE half to single precision.
pub(crate) fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h >> 15) << 31;
    let exp = u32::from((h >> 10) & 0x1f);
    let frac = u32::from(h & 0x3ff);
    let bits = match (exp, frac) {
        (0, 0) => sign,
        (0, f) => {
            // Subnormal: normalise.
            let shift = f.leading_zeros() - 21;
            sign | ((113 - shift) << 23) | (((f << shift) & 0x3ff) << 13)
        }
        (0x1f, f) => sign | 0x7f80_0000 | (f << 13),
        (e, f) => sign | ((e + 112) << 23) | (f << 13),
    };
    f32::from_bits(bits)
}

pub(crate) fn read_matrix(path: &Path, name: &str) -> Result<Matrix, LocalError> {
    let file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut r = BufReader::new(file);
    let mut len_bytes = [0u8; 8];
    r.read_exact(&mut len_bytes)?;
    let header_len = u64::from_le_bytes(len_bytes);
    if header_len == 0 || header_len > MAX_HEADER_BYTES || 8 + header_len > file_len {
        return Err(bad("implausible header length"));
    }
    let mut header = vec![0u8; header_len as usize];
    r.read_exact(&mut header)?;
    let header: Value = serde_json::from_slice(&header).map_err(|e| bad(e.to_string()))?;
    let t = header
        .get(name)
        .ok_or_else(|| bad(format!("no tensor named '{name}'")))?;

    let data_start = 8 + header_len;
    let data_len = file_len - data_start;
    let shape: Vec<u64> = t
        .get("shape")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    let [rows, cols] = shape[..] else {
        return Err(bad("the tensor is not two-dimensional"));
    };
    let range: Vec<u64> = t
        .get("data_offsets")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    let [begin, end] = range[..] else {
        return Err(bad("bad data_offsets"));
    };
    let elem: u64 = match t.get("dtype").and_then(Value::as_str) {
        Some("F32") => 4,
        Some("F16") => 2,
        other => {
            return Err(bad(format!(
                "unsupported dtype {other:?} (F32 and F16 only)"
            )));
        }
    };
    let count = rows
        .checked_mul(cols)
        .ok_or_else(|| bad("shape overflows"))?;
    if rows == 0 || cols == 0 || count > MAX_ELEMENTS as u64 {
        return Err(bad(format!(
            "shape {rows}x{cols} is empty or over the memory cap"
        )));
    }
    if begin > end || end > data_len || end - begin != count * elem {
        return Err(bad("data range does not match the shape"));
    }

    r.seek(SeekFrom::Start(data_start + begin))?;
    let mut data = Vec::with_capacity(count as usize);
    let mut buf = vec![0u8; 64 * 1024 - (64 * 1024) % elem as usize];
    let mut left = (end - begin) as usize;
    while left > 0 {
        let take = left.min(buf.len());
        r.read_exact(&mut buf[..take])?;
        match elem {
            4 => data.extend(
                buf[..take]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f32::from_le_bytes(*c)),
            ),
            _ => data.extend(
                buf[..take]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| f16_to_f32(u16::from_le_bytes(*c))),
            ),
        }
        left -= take;
    }
    Ok(Matrix {
        rows: rows as usize,
        cols: cols as usize,
        data,
    })
}
