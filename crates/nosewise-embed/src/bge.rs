//! `BAAI/bge-small-en-v1.5` on the CPU, with candle.

use std::path::Path;

use candle_core::{Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, DTYPE};
use nosewise_core::embed::{EmbedError, Embedder, Space, normalize};
use tokenizers::{Encoding, PaddingParams, Tokenizer, TruncationParams, pad_encodings};

use crate::files::{ModelError, ModelFile, read_verified};

pub(crate) const MODEL: &str = "BAAI/bge-small-en-v1.5";
pub(crate) const REVISION: &str = "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a";
const CONFIG: ModelFile = ModelFile {
    name: "config.json",
    size: 743,
    sha256: "094f8e891b932f2000c92cfc663bac4c62069f5d8af5b5278c4306aef3084750",
};
const TOKENIZER: ModelFile = ModelFile {
    name: "tokenizer.json",
    size: 711_396,
    sha256: "d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66",
};
const WEIGHTS: ModelFile = ModelFile {
    name: "model.safetensors",
    size: 133_466_304,
    sha256: "3c9f31665447c8911517620762200d2245a2518d6e7208acc78cd9db317e21ad",
};
pub(crate) const FILES: [ModelFile; 3] = [CONFIG, TOKENIZER, WEIGHTS];

/// The model card's instruction, for queries only.
const QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";
const MAX_TOKENS: usize = 512;

/// Limits on one forward pass. Memory for attention grows with
/// texts x longest^2, so the second limit counts padded tokens. On an M4, 1024
/// to 4096 padded tokens were equally fast and only memory grew.
const BATCH_TEXTS: usize = 32;
const BATCH_TOKENS: usize = 2048;

pub struct BgeSmall {
    model: BertModel,
    tokenizer: Tokenizer,
    space: Space,
}

impl BgeSmall {
    /// Loads the model from a folder that [`fetch`](crate::fetch) made. Every
    /// file is checked against its pinned SHA-256; the network is not used.
    pub fn load(dir: &Path) -> Result<Self, ModelError> {
        let invalid = |e: &dyn std::fmt::Display| ModelError::Invalid(e.to_string());
        let config =
            serde_json::from_slice(&read_verified(dir, &CONFIG)?).map_err(|e| invalid(&e))?;
        let mut tokenizer =
            Tokenizer::from_bytes(read_verified(dir, &TOKENIZER)?).map_err(|e| invalid(&e))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: MAX_TOKENS,
                ..Default::default()
            }))
            .map_err(|e| invalid(&e))?;
        // Padding happens per batch, after sorting by length.
        tokenizer.with_padding(None);
        // Read into memory rather than mapped: the bytes that were hashed are
        // the bytes used, even if the file changes later.
        let weights = read_verified(dir, &WEIGHTS)?;
        let model = VarBuilder::from_buffered_safetensors(weights, DTYPE, &Device::Cpu)
            .and_then(|vb| BertModel::load(vb, &config))
            .map_err(|e| invalid(&e))?;
        Ok(BgeSmall {
            model,
            tokenizer,
            space: Space {
                model: MODEL.into(),
                revision: REVISION.into(),
                dimension: 384,
                modality: "text".into(),
                pooling: "cls".into(),
                normalized: true,
                max_tokens: MAX_TOKENS,
                query_prefix: QUERY_PREFIX.into(),
                document_prefix: String::new(),
            },
        })
    }

    /// Turns the query instruction on (the default) or off. Document vectors
    /// are the same either way; see [`Space::document_id`].
    pub fn with_query_prefix(mut self, on: bool) -> Self {
        self.space.query_prefix = if on { QUERY_PREFIX } else { "" }.into();
        self
    }

    fn encode(&self, texts: Vec<&str>) -> Result<Vec<Encoding>, EmbedError> {
        self.tokenizer
            .encode_batch_fast(texts, true)
            .map_err(failed)
    }

    fn embed(&self, texts: Vec<&str>) -> Result<Vec<Vec<f32>>, EmbedError> {
        let mut encodings = self.encode(texts)?;
        let lengths: Vec<_> = encodings.iter().map(Encoding::len).collect();
        let mut vectors = vec![vec![]; encodings.len()];
        for batch in batches(&lengths) {
            let mut inputs: Vec<_> = batch
                .iter()
                .map(|&i| std::mem::take(&mut encodings[i]))
                .collect();
            pad_encodings(&mut inputs, &PaddingParams::default()).map_err(failed)?;
            for (&i, vector) in batch.iter().zip(self.forward(&inputs).map_err(failed)?) {
                vectors[i] = normalize(vector)?;
            }
        }
        Ok(vectors)
    }

    /// The unnormalised `[CLS]` output for encodings of equal length.
    fn forward(&self, inputs: &[Encoding]) -> candle_core::Result<Vec<Vec<f32>>> {
        let tensor = |part: fn(&Encoding) -> &[u32]| {
            let flat: Vec<u32> = inputs.iter().flat_map(part).copied().collect();
            Tensor::from_vec(flat, (inputs.len(), inputs[0].len()), &Device::Cpu)
        };
        self.model
            .forward(
                &tensor(Encoding::get_ids)?,
                &tensor(Encoding::get_type_ids)?,
                Some(&tensor(Encoding::get_attention_mask)?),
            )?
            .i((.., 0))?
            .to_vec2()
    }
}

impl Embedder for BgeSmall {
    fn space(&self) -> &Space {
        &self.space
    }

    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.embed(texts.iter().map(String::as_str).collect())
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let text = format!("{}{text}", self.space.query_prefix);
        Ok(self.embed(vec![&text])?.remove(0))
    }
}

fn failed(e: impl std::fmt::Display) -> EmbedError {
    EmbedError(e.to_string())
}

/// Groups texts of similar length, shortest first, within the batch limits.
/// Returns indexes into `lengths`.
fn batches(lengths: &[usize]) -> Vec<Vec<usize>> {
    let mut order: Vec<_> = (0..lengths.len()).collect();
    order.sort_by_key(|&i| lengths[i]);
    let mut batches: Vec<Vec<usize>> = vec![];
    for i in order {
        match batches.last_mut() {
            // `i` is the longest so far, so it sets the padded length.
            Some(b) if b.len() < BATCH_TEXTS && (b.len() + 1) * lengths[i] <= BATCH_TOKENS => {
                b.push(i)
            }
            _ => batches.push(vec![i]),
        }
    }
    batches
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn batches_keep_every_text_and_stay_within_the_limits() {
        let lengths: Vec<_> = (0..200).map(|i| 2 + (i * 7919) % 511).collect();
        let batches = batches(&lengths);
        for b in &batches {
            let longest = b.iter().map(|&i| lengths[i]).max().unwrap();
            assert!(b.len() <= BATCH_TEXTS && b.len() * longest <= BATCH_TOKENS);
        }
        let mut all = batches.concat();
        assert!(all.is_sorted_by_key(|&i| lengths[i]));
        all.sort();
        assert_eq!(all, (0..200).collect::<Vec<_>>());
    }

    #[test]
    fn batches_edge_cases() {
        assert!(batches(&[]).is_empty());
        assert_eq!(batches(&[5; 33]).len(), 2);
        assert_eq!(batches(&[512, 3, 512]), [[1, 0, 2]]);
    }

    #[test]
    fn an_empty_folder_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let e = BgeSmall::load(dir.path()).err().unwrap();
        assert!(matches!(e, ModelError::Missing(_)), "{e}");
        assert!(e.to_string().contains("fetch the model first"), "{e}");
    }

    fn model_dir() -> PathBuf {
        std::env::var_os("NOSEWISE_MODEL_DIR")
            .expect("NOSEWISE_MODEL_DIR must name the model folder")
            .into()
    }

    fn load() -> BgeSmall {
        BgeSmall::load(&model_dir()).unwrap()
    }

    fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    /// 40 texts from 3 to 512 tokens, out of length order.
    fn mixed_texts() -> Vec<String> {
        (0..40)
            .map(|i| format!("Text {i} about boats. ").repeat(1 + (i * 17) % 90))
            .chain([String::new()])
            .collect()
    }

    #[derive(serde::Deserialize)]
    struct Reference {
        name: String,
        query: bool,
        prefix: bool,
        text: String,
        ids: Vec<u32>,
        vector: Vec<f32>,
    }

    #[test]
    #[ignore = "needs NOSEWISE_MODEL_DIR"]
    fn agrees_with_the_reference_vectors() {
        let cases: Vec<Reference> =
            serde_json::from_str(include_str!("../fixtures/bge_reference.json")).unwrap();
        assert!(cases.len() >= 5);
        let mut model = load();
        for case in cases {
            model = model.with_query_prefix(case.prefix);
            let (input, vector) = if case.query {
                let input = format!("{}{}", model.space.query_prefix, case.text);
                (input, model.embed_query(&case.text).unwrap())
            } else {
                let texts = [case.text.clone()];
                (case.text, model.embed_documents(&texts).unwrap().remove(0))
            };
            assert_eq!(model.encode(vec![&input]).unwrap()[0].get_ids(), case.ids);
            let difference = largest_difference(&vector, &case.vector);
            println!("{}: largest difference {difference:e}", case.name);
            assert!(difference < 2e-6, "{}: {difference:e}", case.name);
        }
    }

    #[test]
    #[ignore = "needs NOSEWISE_MODEL_DIR"]
    fn a_batch_gives_the_same_vectors_as_one_at_a_time() {
        let model = load();
        let texts = mixed_texts();
        let batch = model.embed_documents(&texts).unwrap();
        assert_eq!(batch.len(), texts.len());
        let mut worst = 0f32;
        for (text, vector) in texts.iter().zip(&batch) {
            let single = model.embed_documents(std::slice::from_ref(text)).unwrap();
            worst = worst.max(largest_difference(&single[0], vector));
            let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-6, "{norm}");
            assert_eq!(vector.len(), model.space().dimension);
        }
        println!("largest difference {worst:e}");
        assert!(worst < 2e-6, "{worst:e}");
        assert!(model.embed_documents(&[]).unwrap().is_empty());
    }

    #[test]
    #[ignore = "needs NOSEWISE_MODEL_DIR"]
    fn the_same_call_gives_the_same_bits() {
        let texts = mixed_texts();
        let (a, b) = (load(), load());
        let first = a.embed_documents(&texts).unwrap();
        assert_eq!(first, a.embed_documents(&texts).unwrap());
        assert_eq!(first, b.embed_documents(&texts).unwrap());
    }

    #[test]
    #[ignore = "needs NOSEWISE_MODEL_DIR"]
    fn text_over_the_limit_is_cut() {
        let model = load();
        let kept = "boat ".repeat(MAX_TOKENS - 2);
        let encoded = model.encode(vec![&kept]).unwrap();
        assert_eq!(encoded[0].len(), MAX_TOKENS);
        let vectors = model
            .embed_documents(&[format!("{kept} engine oil"), kept])
            .unwrap();
        assert_eq!(vectors[0], vectors[1]);
        let long = "boat ".repeat(MAX_TOKENS * 2);
        model.embed_query(&long).unwrap();
    }

    #[test]
    #[ignore = "needs NOSEWISE_MODEL_DIR"]
    fn the_prefix_changes_queries_and_not_documents() {
        let texts = ["a small boat".to_owned()];
        let with = load();
        let without = load().with_query_prefix(false);
        assert_ne!(with.space().id(), without.space().id());
        assert_eq!(with.space().document_id(), without.space().document_id());
        assert_eq!(
            with.embed_documents(&texts).unwrap(),
            without.embed_documents(&texts).unwrap()
        );
        let query = without.embed_query(&texts[0]).unwrap();
        assert_ne!(with.embed_query(&texts[0]).unwrap(), query);
        assert_eq!(without.embed_documents(&texts).unwrap()[0], query);
    }

    #[test]
    #[ignore = "needs NOSEWISE_MODEL_DIR"]
    fn one_changed_bit_or_a_missing_file_is_refused() {
        let copy = tempfile::tempdir().unwrap();
        for file in FILES {
            fs::copy(model_dir().join(file.name), copy.path().join(file.name)).unwrap();
        }
        BgeSmall::load(copy.path()).unwrap();
        for file in FILES {
            let path = copy.path().join(file.name);
            let good = fs::read(&path).unwrap();
            let mut bad = good.clone();
            *bad.last_mut().unwrap() ^= 1;
            fs::write(&path, bad).unwrap();
            let e = BgeSmall::load(copy.path()).err().unwrap();
            assert!(matches!(e, ModelError::Hash { .. }), "{}: {e}", file.name);
            fs::remove_file(&path).unwrap();
            let e = BgeSmall::load(copy.path()).err().unwrap();
            assert!(matches!(e, ModelError::Missing(_)), "{}: {e}", file.name);
            fs::write(&path, good).unwrap();
        }
    }
}
