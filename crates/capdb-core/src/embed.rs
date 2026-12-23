//! Embedding contract. Vectors from different [`Space`]s are never compared.

use serde::{Deserialize, Serialize};

use crate::collection::sha256_hex;

/// Everything that changes what a vector means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    pub model: String,
    pub revision: String,
    pub dimension: usize,
    pub modality: String,
    pub pooling: String,
    pub normalized: bool,
    /// Longest input in tokens; the rest is cut.
    pub max_tokens: usize,
    pub query_prefix: String,
    pub document_prefix: String,
}

impl Space {
    /// Short stable id of the whole space.
    pub fn id(&self) -> String {
        let json = serde_json::to_vec(self).expect("a Space always serializes");
        sha256_hex(&json)[..16].to_owned()
    }

    /// Like [`id`](Self::id), without the query prefix, which does not affect
    /// document vectors. Compare stored vectors by this one, so that a changed
    /// query prefix does not mean embedding every document again.
    pub fn document_id(&self) -> String {
        Space {
            query_prefix: String::new(),
            ..self.clone()
        }
        .id()
    }
}

#[derive(Debug, thiserror::Error)]
#[error("embedding failed: {0}")]
pub struct EmbedError(pub String);

/// Results are unit length and in input order.
pub trait Embedder: Send + Sync {
    fn space(&self) -> &Space;
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError>;
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError>;
}

/// Scales to unit length. Empty, zero and non-finite vectors are errors,
/// because the store would turn them into `NaN` scores.
pub fn normalize(mut v: Vec<f32>) -> Result<Vec<f32>, EmbedError> {
    let norm = v
        .iter()
        .map(|x| f64::from(*x) * f64::from(*x))
        .sum::<f64>()
        .sqrt();
    if !norm.is_finite() || norm < 1e-12 {
        return Err(EmbedError("zero or non-finite vector".into()));
    }
    for x in &mut v {
        *x = (f64::from(*x) / norm) as f32;
    }
    Ok(v)
}

/// Deterministic bag-of-words hashing. For tests only: it matches shared
/// words, not meaning.
pub struct StubEmbedder {
    space: Space,
}

impl Default for StubEmbedder {
    fn default() -> Self {
        StubEmbedder {
            space: Space {
                model: "stub-bag-of-words".into(),
                revision: "1".into(),
                dimension: 64,
                modality: "text".into(),
                pooling: "sum".into(),
                normalized: true,
                max_tokens: usize::MAX,
                query_prefix: String::new(),
                document_prefix: String::new(),
            },
        }
    }
}

impl Embedder for StubEmbedder {
    fn space(&self) -> &Space {
        &self.space
    }

    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        texts.iter().map(|t| self.embed_query(t)).collect()
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let mut v = vec![0.0; self.space.dimension];
        for token in crate::rank::tokens(text) {
            let h = sha256_hex(token.as_bytes());
            let slot = usize::from_str_radix(&h[..8], 16).expect("hex") % v.len();
            v[slot] += 1.0;
        }
        normalize(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_id_changes_with_any_field() {
        let a = StubEmbedder::default().space;
        let mut b = a.clone();
        b.query_prefix = "query: ".into();
        assert_ne!(a.id(), b.id());
        assert_eq!(a.id(), a.clone().id());
    }

    #[test]
    fn document_id_ignores_only_the_query_prefix() {
        let a = StubEmbedder::default().space;
        let mut b = a.clone();
        b.query_prefix = "query: ".into();
        assert_eq!(a.document_id(), b.document_id());
        b.document_prefix = "passage: ".into();
        assert_ne!(a.document_id(), b.document_id());
    }

    #[test]
    fn zero_vectors_are_errors() {
        assert!(normalize(vec![0.0; 4]).is_err());
        assert!(normalize(vec![f32::NAN]).is_err());
        assert_eq!(normalize(vec![3.0, 4.0]).unwrap(), vec![0.6, 0.8]);
    }
}
