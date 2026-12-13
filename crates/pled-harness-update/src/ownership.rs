//! Windows Setup and `pled windows-integration` share the same ownership rules.

use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ownership {
    Missing,
    Ours,
    Foreign,
}

impl Ownership {
    pub fn classify(actual: Option<&str>, expected: &str) -> Self {
        match actual {
            None => Self::Missing,
            Some(value) if value.eq_ignore_ascii_case(expected) => Self::Ours,
            Some(_) => Self::Foreign,
        }
    }

    /// Like install.ps1, identify legacy builds by both hidden subcommands, never
    /// by running an unknown executable. This distinguishes editions, not signatures.
    pub fn windows_exe(path: &Path) -> io::Result<Self> {
        match fs::symlink_metadata(path) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::Missing),
            Err(err) => return Err(err),
            Ok(meta) if linked(&meta) || !meta.is_file() => return Ok(Self::Foreign),
            Ok(_) => {}
        }
        let mut file = fs::File::open(path)?;
        let mut magic = [0; 2];
        match file.read_exact(&mut magic) {
            Err(err) if err.kind() == ErrorKind::UnexpectedEof => return Ok(Self::Foreign),
            Err(err) => return Err(err),
            Ok(()) if &magic != b"MZ" => return Ok(Self::Foreign),
            Ok(()) => {}
        }
        const INTEGRATION: &[u8] = b"windows-integration";
        const BRIDGE: &[u8] = b"mcp-bridge";
        let mut buf = [0; 64 * 1024];
        let mut overlap = 0;
        let (mut integration, mut bridge) = (false, false);
        loop {
            let read = file.read(&mut buf[overlap..])?;
            if read == 0 {
                return Ok(Self::Foreign);
            }
            let end = overlap + read;
            let contains = |key: &[u8]| buf[..end].windows(key.len()).any(|part| part == key);
            integration = integration || contains(INTEGRATION);
            bridge = bridge || contains(BRIDGE);
            if integration && bridge {
                return Ok(Self::Ours);
            }
            // A marker can straddle two reads, including a short read.
            overlap = end.min(INTEGRATION.len().max(BRIDGE.len()) - 1);
            buf.copy_within(end - overlap..end, 0);
        }
    }
}

/// `symlink_metadata` also reports junctions and other reparse points as
/// ordinary files or directories on Windows. Do not follow them.
pub fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}
