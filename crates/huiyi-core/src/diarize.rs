//! 声纹分人：用 CAM++ 提取声音特征，按余弦相似度把同一路里的句子归到同一个声音。
//!
//! 只区分电脑声音这一路（麦克风就是我）；整场重新分人与跨会议声纹库留到后续。
//! 参考实现：`huiyi/src/HuiYi.Core/Speakers.cs` 的 `Voiceprints` / `SpeakerTagger`。

use crate::asr::SAMPLE_RATE;
use crate::error::{CoreError, Result};
use crate::models::ModelStore;
use sherpa_onnx::{SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};

/// 两句话算同一个声音的相似度下限。
pub const DEFAULT_THRESHOLD: f32 = 0.62;
/// 太短的句子声纹不可靠，直接不参与分人。
pub const MIN_SECONDS: f32 = 0.8;

/// 声纹提取器；创建一次，多次复用。
pub struct Voiceprints {
    extractor: SpeakerEmbeddingExtractor,
}

impl Voiceprints {
    pub fn create(store: &ModelStore) -> Result<Self> {
        if !store.is_speaker_ready() {
            return Err(CoreError::Message(
                "声纹模型尚未下载，请先运行 huiyi-cli models".into(),
            ));
        }
        let config = SpeakerEmbeddingExtractorConfig {
            model: Some(store.speaker_model_path().to_string_lossy().into_owned()),
            num_threads: 2,
            debug: false,
            provider: Some("cpu".into()),
        };
        let extractor = SpeakerEmbeddingExtractor::create(&config)
            .ok_or_else(|| CoreError::Message("声纹模型无法加载".into()))?;
        Ok(Self { extractor })
    }

    /// 一句话的声纹；太短或模型没准备好时返回 None。
    pub fn embed(&self, samples: &[f32]) -> Option<Vec<f32>> {
        if samples.len() < (SAMPLE_RATE as f32 * MIN_SECONDS) as usize {
            return None;
        }
        let stream = self.extractor.create_stream()?;
        stream.accept_waveform(SAMPLE_RATE as i32, samples);
        stream.input_finished();
        if !self.extractor.is_ready(&stream) {
            return None;
        }
        let mut embedding = self.extractor.compute(&stream)?;
        normalize(&mut embedding);
        Some(embedding)
    }
}

fn normalize(vector: &mut [f32]) {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 1e-6 {
        for value in vector.iter_mut() {
            *value /= norm;
        }
    }
}

/// 余弦相似度；两边都归一化时就是点积。
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// 在线分人：来一句声纹，命中已有声音就返回旧编号，否则新建一个。
pub struct Tagger {
    centroids: Vec<Vec<f32>>,
    threshold: f32,
}

impl Tagger {
    pub fn new(threshold: f32) -> Self {
        Self {
            centroids: Vec::new(),
            threshold,
        }
    }

    pub fn with_default_threshold() -> Self {
        Self::new(DEFAULT_THRESHOLD)
    }

    /// 返回声音编号（从 0 开始）。
    pub fn assign(&mut self, embedding: &[f32]) -> i32 {
        let mut probe = embedding.to_vec();
        normalize(&mut probe);
        let mut best: Option<(usize, f32)> = None;
        for (index, centroid) in self.centroids.iter().enumerate() {
            let score = cosine(centroid, &probe);
            if best.map(|(_, top)| score > top).unwrap_or(true) {
                best = Some((index, score));
            }
        }
        match best {
            Some((index, score)) if score >= self.threshold => {
                // 质心做滑动平均，越说越准。
                let centroid = &mut self.centroids[index];
                for (value, incoming) in centroid.iter_mut().zip(&probe) {
                    *value += *incoming;
                }
                normalize(centroid);
                index as i32
            }
            _ => {
                self.centroids.push(probe);
                (self.centroids.len() - 1) as i32
            }
        }
    }

    pub fn len(&self) -> usize {
        self.centroids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.centroids.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_is_one_for_normalized_equal_vectors() {
        let a = vec![0.6, 0.8];
        let b = vec![0.6, 0.8];
        assert!((cosine(&a, &b) - 1.0).abs() < 1e-6);
        assert!(cosine(&a, &[0.8, -0.6]).abs() < 1e-6);
        assert_eq!(cosine(&a, &[1.0]), 0.0);
    }

    #[test]
    fn tagger_groups_similar_embeddings() {
        let mut tagger = Tagger::new(0.9);
        let first = tagger.assign(&[0.9, 0.1, 0.0]);
        let same = tagger.assign(&[0.88, 0.12, 0.02]);
        assert_eq!(first, 0);
        assert_eq!(same, 0);
        let other = tagger.assign(&[0.0, 0.2, 0.98]);
        assert_eq!(other, 1);
        assert_eq!(tagger.len(), 2);
    }

    #[test]
    fn tagger_rejects_vectors_that_only_share_a_little() {
        let mut tagger = Tagger::new(0.95);
        assert_eq!(tagger.assign(&[1.0, 0.0]), 0);
        assert_eq!(tagger.assign(&[0.6, 0.8]), 1);
    }
}
