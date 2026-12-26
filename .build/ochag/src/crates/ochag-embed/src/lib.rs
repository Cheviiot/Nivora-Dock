//! The only neural component of Ochag: a compact multilingual embedder.
//!
//! `multilingual-e5-small` int8 ONNX (384 dimensions, 256 tokens) turns a text
//! into a vector in tens of milliseconds on one CPU thread. It exists only to
//! help search and the memory librarian find related records; there is no
//! generative model, no chat and no network calls at runtime.

use ochag_core::{EMBED_DIM, EMBED_MODEL};
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

pub const MAX_TOKENS: usize = 256;
pub use ochag_core::{EMBED_DIM as DIM, EMBED_MODEL as MODEL_NAME};

#[derive(Debug)]
pub struct EmbedError(pub String);

impl fmt::Display for EmbedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for EmbedError {}

impl EmbedError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    fn from_error<E: fmt::Display>(context: &str, error: E) -> Self {
        Self(format!("{context}: {error}"))
    }
}

pub type EmbedResult<T> = Result<T, EmbedError>;

/// The E5 sentence embedder loaded from a local model directory.
pub struct E5Embedder {
    session: Mutex<Session>,
    tokenizer: Mutex<Tokenizer>,
    has_token_type_ids: bool,
}

impl E5Embedder {
    /// Load `model_quantized.onnx` and `tokenizer.json` from `model_dir`.
    pub fn from_dir(model_dir: impl AsRef<Path>) -> EmbedResult<Self> {
        let model_dir = model_dir.as_ref();
        let model_path = model_dir.join("model_quantized.onnx");
        let tokenizer_path = model_dir.join("tokenizer.json");
        if !model_path.is_file() {
            return Err(EmbedError::new(format!(
                "нет модели {} (ожидается {EMBED_MODEL})",
                model_path.display()
            )));
        }
        if !tokenizer_path.is_file() {
            return Err(EmbedError::new(format!(
                "нет токенизатора {}",
                tokenizer_path.display()
            )));
        }
        let env = ort::init()
            .with_name("ochag")
            .build()
            .map_err(|error| EmbedError::from_error("среда ONNX", error))?;
        let threads = std::env::var("OCHAG_EMBED_THREADS")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value >= 1)
            .unwrap_or(1)
            .min(8);
        let session = Session::builder(&env)
            .map_err(|error| EmbedError::from_error("сборка ONNX-сессии", error))?
            .with_intra_threads(threads)
            .map_err(|error| EmbedError::from_error("потоки ONNX", error))?
            .with_inter_threads(1)
            .map_err(|error| EmbedError::from_error("потоки ONNX", error))?
            .with_optimization_level(GraphOptimizationLevel::Level1)
            .map_err(|error| EmbedError::from_error("оптимизация ONNX", error))?
            .commit_from_file(model_path)
            .map_err(|error| EmbedError::from_error("загрузка модели ONNX", error))?;
        let has_token_type_ids = session
            .inputs()
            .iter()
            .any(|input| input.name() == "token_type_ids");
        let mut tokenizer = Tokenizer::from_file(&tokenizer_path)
            .map_err(|error| EmbedError::from_error("загрузка токенизатора", error))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: MAX_TOKENS,
                ..Default::default()
            }))
            .map_err(|error| EmbedError::from_error("обрезка токенов", error))?;
        tokenizer.with_padding(Some(PaddingParams {
            strategy: PaddingStrategy::BatchLongest,
            pad_id: 1,
            pad_token: "<pad>".to_owned(),
            ..Default::default()
        }));
        Ok(Self {
            session: Mutex::new(session),
            tokenizer: Mutex::new(tokenizer),
            has_token_type_ids,
        })
    }

    fn lock_session(&self) -> EmbedResult<MutexGuard<'_, Session>> {
        self.session
            .lock()
            .map_err(|_| EmbedError::new("сессия эмбеддера заблокирована"))
    }

    fn lock_tokenizer(&self) -> EmbedResult<MutexGuard<'_, Tokenizer>> {
        self.tokenizer
            .lock()
            .map_err(|_| EmbedError::new("токенизатор заблокирован"))
    }

    /// Embed a search query (`query: ` prefix as the E5 model expects).
    pub fn embed_query(&self, text: &str) -> EmbedResult<Vec<f32>> {
        let mut vectors = self.embed_prefixed(&[format!("query: {text}")])?;
        vectors
            .pop()
            .ok_or_else(|| EmbedError::new("пустой вектор запроса"))
    }

    /// Embed passages (`passage: ` prefix).
    pub fn embed_passages(&self, texts: &[String]) -> EmbedResult<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let prefixed: Vec<String> = texts
            .iter()
            .map(|text| format!("passage: {text}"))
            .collect();
        self.embed_prefixed(&prefixed)
    }

    fn embed_prefixed(&self, texts: &[String]) -> EmbedResult<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let (batch, seq, ids, mask) = {
            let tokenizer = self.lock_tokenizer()?;
            let encodings = tokenizer
                .encode_batch(texts.to_vec(), true)
                .map_err(|error| EmbedError::from_error("токенизация", error))?;
            if encodings.is_empty() {
                return Err(EmbedError::new("токенизатор вернул пустой батч"));
            }
            let seq = encodings[0].get_ids().len();
            let batch = encodings.len();
            let mut ids = Vec::with_capacity(batch * seq);
            let mut mask = Vec::with_capacity(batch * seq);
            for encoding in &encodings {
                let row_ids = encoding.get_ids();
                let row_mask = encoding.get_attention_mask();
                if row_ids.len() != seq {
                    return Err(EmbedError::new(
                        "батч токенов получился разной длины: проверь padding",
                    ));
                }
                ids.extend(row_ids.iter().map(|value| i64::from(*value)));
                mask.extend(row_mask.iter().map(|value| i64::from(*value)));
            }
            (batch, seq, ids, mask)
        };

        let ids_tensor = Tensor::<i64>::from_array(([batch as i64, seq as i64], ids))
            .map_err(|error| EmbedError::from_error("тензор input_ids", error))?;
        let mask_tensor = Tensor::<i64>::from_array(([batch as i64, seq as i64], mask.clone()))
            .map_err(|error| EmbedError::from_error("тензор attention_mask", error))?;

        let mut session = self.lock_session()?;
        let outputs = if self.has_token_type_ids {
            let type_ids = vec![0i64; batch * seq];
            let type_tensor = Tensor::<i64>::from_array(([batch as i64, seq as i64], type_ids))
                .map_err(|error| EmbedError::from_error("тензор token_type_ids", error))?;
            session.run(ort::inputs![
                "input_ids" => ids_tensor,
                "attention_mask" => mask_tensor,
                "token_type_ids" => type_tensor
            ])
        } else {
            session.run(ort::inputs![
                "input_ids" => ids_tensor,
                "attention_mask" => mask_tensor
            ])
        }
        .map_err(|error| EmbedError::from_error("вывод модели", error))?;
        let Some((_, output)) = outputs.into_iter().next() else {
            return Err(EmbedError::new("модель не вернула выходной тензор"));
        };
        let (shape, hidden) = output
            .try_extract_tensor::<f32>()
            .map_err(|error| EmbedError::from_error("извлечение вектора", error))?;

        let dims: Vec<i64> = shape.iter().copied().collect();
        let hidden_dim = dims.get(2).copied().unwrap_or(EMBED_DIM as i64) as usize;
        let expected = batch * seq * hidden_dim;
        if hidden_dim != EMBED_DIM || hidden.len() != expected {
            return Err(EmbedError::new(format!(
                "неожиданная форма выхода модели: {dims:?} (элементов {})",
                hidden.len()
            )));
        }

        let mut vectors = Vec::with_capacity(batch);
        for b in 0..batch {
            let mut pooled = vec![0.0f32; EMBED_DIM];
            let mut weight_sum = 0.0f32;
            for s in 0..seq {
                let weight = mask[b * seq + s] as f32;
                if weight == 0.0 {
                    continue;
                }
                weight_sum += weight;
                let start = (b * seq + s) * hidden_dim;
                for d in 0..EMBED_DIM {
                    pooled[d] += hidden[start + d] * weight;
                }
            }
            let denom = weight_sum.max(1e-9);
            for value in &mut pooled {
                *value /= denom;
            }
            let norm = pooled.iter().map(|value| value * value).sum::<f32>().sqrt();
            let norm = norm.max(1e-12);
            for value in &mut pooled {
                *value /= norm;
            }
            vectors.push(pooled);
        }
        Ok(vectors)
    }
}

/// Cosine similarity of two normalized vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_the_old_python_model() {
        assert_eq!(MODEL_NAME, "multilingual-e5-small-int8-256");
        assert_eq!(DIM, 384);
        assert_eq!(MAX_TOKENS, 256);
    }

    #[test]
    fn cosine_of_normalized_vectors() {
        let mut a = vec![0.0f32; EMBED_DIM];
        let mut b = vec![0.0f32; EMBED_DIM];
        a[0] = 1.0;
        b[0] = 0.6;
        b[1] = 0.8;
        assert!((cosine(&a, &b) - 0.6).abs() < 1e-6);
        assert_eq!(cosine(&a, &[1.0]), 0.0);
    }
}
