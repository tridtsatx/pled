//! A model2vec static model: a token-embedding table pooled by mean, optionally L2
//! normalised. No transformer runs; embedding a text is a tokenizer pass plus a few row
//! additions, a few microseconds per sentence on one core.

use std::path::Path;

use serde_json::Value;

use super::LocalError;
use super::safetensors::read_matrix;
use super::wordpiece::WordPiece;

/// Tokens pooled per text (model2vec's own default).
const MAX_TOKENS: usize = 512;

pub(crate) struct StaticModel {
    tokenizer: WordPiece,
    table: Vec<f32>,
    dim: usize,
    normalize: bool,
}

impl StaticModel {
    /// Load `model.safetensors`, `tokenizer.json` and `config.json` from `dir`.
    pub(crate) fn load(dir: &Path) -> Result<Self, LocalError> {
        let tokenizer = WordPiece::from_json(&std::fs::read(dir.join("tokenizer.json"))?)?;
        let config: Value = serde_json::from_slice(&std::fs::read(dir.join("config.json"))?)
            .map_err(|e| LocalError::Model(format!("config.json: {e}")))?;
        let normalize = config
            .get("normalize")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let m = read_matrix(&dir.join("model.safetensors"), "embeddings")?;
        if m.rows < tokenizer.id_bound() {
            return Err(LocalError::Model(format!(
                "the embedding table has {} rows for a vocabulary of {}",
                m.rows,
                tokenizer.id_bound()
            )));
        }
        Ok(Self {
            tokenizer,
            table: m.data,
            dim: m.cols,
            normalize,
        })
    }

    #[cfg(test)]
    pub(crate) fn dim(&self) -> usize {
        self.dim
    }

    /// Mean of the token rows (L2 normalised when the model says so). A text without a
    /// single known token gives the zero vector, which matches nothing.
    pub(crate) fn embed(&self, text: &str) -> Vec<f32> {
        let ids = self.tokenizer.encode(text);
        let mut out = vec![0.0f32; self.dim];
        let used = &ids[..ids.len().min(MAX_TOKENS)];
        for id in used {
            let row = &self.table[*id as usize * self.dim..][..self.dim];
            for (o, x) in out.iter_mut().zip(row) {
                *o += x;
            }
        }
        if !used.is_empty() {
            let n = used.len() as f32;
            out.iter_mut().for_each(|o| *o /= n);
        }
        if self.normalize {
            let norm = out.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 0.0 {
                out.iter_mut().for_each(|o| *o /= norm);
            }
        }
        out
    }
}
