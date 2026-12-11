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
/// 一句里换人的判据：相邻窗口的声纹相似度低于它，就当作换了个人。
pub const CHANGE_THRESHOLD: f32 = 0.45;
/// 换人点两侧至少要有这么多秒，避免把同一句话切碎。
pub const CHANGE_MIN_SECONDS: f32 = 1.2;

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

    /// 在一段连续语音里找换人点，返回切分处的样本下标。
    ///
    /// VAD 只看停顿，两个人接着说话不带停顿时会并成一句；这里在句内扫一遍切点，
    /// 比较切点左右各一段的声纹，最不像的位置如果低于下限，就在那里切开，
    /// 让两边各自识别、各自分人。
    pub fn find_change(&self, samples: &[f32]) -> Option<usize> {
        let scores = self.change_scores(samples)?;
        pick_change(&scores, CHANGE_THRESHOLD)
    }

    /// 一句里可能有好几次换人（A、B、A 连着说），切开后两边再各找一次。
    pub fn find_changes(&self, samples: &[f32]) -> Vec<usize> {
        let mut cuts = Vec::new();
        self.collect_changes(samples, 0, &mut cuts);
        cuts.sort_unstable();
        cuts
    }

    fn collect_changes(&self, samples: &[f32], offset: usize, cuts: &mut Vec<usize>) {
        let Some(local) = self.find_change(samples) else {
            return;
        };
        if local == 0 || local >= samples.len() {
            return;
        }
        cuts.push(offset + local);
        self.collect_changes(&samples[..local], offset, cuts);
        self.collect_changes(&samples[local..], offset + local, cuts);
    }

    fn change_scores(&self, samples: &[f32]) -> Option<Vec<(usize, f32)>> {
        let rate = SAMPLE_RATE as usize;
        let window = (0.8 * rate as f32) as usize;
        let min_side = (CHANGE_MIN_SECONDS * rate as f32) as usize;
        if samples.len() < window * 2 || samples.len() < min_side * 2 {
            return None;
        }
        let span = samples.len() - window * 2;
        let mut hop = (0.2 * rate as f32) as usize;
        // 最多扫约 60 个切点，长句别为一句花太多时间。
        if span / hop > 60 {
            hop = span / 60 + 1;
        }
        let mut scores: Vec<(usize, f32)> = Vec::new();
        let mut at = window.max(min_side);
        while at + window <= samples.len() && samples.len() - at >= min_side {
            let left = self.embed(&samples[at - window..at]);
            let right = self.embed(&samples[at..at + window]);
            if let (Some(left), Some(right)) = (left, right) {
                scores.push((at, cosine(&left, &right)));
            }
            at += hop;
        }
        Some(scores)
    }
}

/// 切点要同时满足两条：够低，且明显低于这句里的中位相似度。
/// 同一个人换内容时相似度也会抖到 0.35 上下，只有真的换了人才会掉到一半以下。
fn pick_change(scores: &[(usize, f32)], threshold: f32) -> Option<usize> {
    if scores.is_empty() {
        return None;
    }
    let mut values: Vec<f32> = scores.iter().map(|(_, score)| *score).collect();
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = values[values.len() / 2];
    let (mut index, (_, low)) = scores
        .iter()
        .enumerate()
        .min_by(|a, b| a.1 .1.partial_cmp(&b.1 .1).unwrap_or(std::cmp::Ordering::Equal))?;
    let low = *low;
    if !(low < threshold && low < median * 0.55) {
        return None;
    }
    // 低谷是一段而不是一个点；取最早的那头，晚切会吃掉下一个人开口的第一个字。
    while index > 0 && scores[index - 1].1 < low * 1.6 {
        index -= 1;
    }
    Some(scores[index].0)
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

    #[test]
    fn change_point_must_stand_out_from_the_rest() {
        let scores = [(1_000, 0.8), (2_000, 0.3), (3_000, 0.55)];
        assert_eq!(pick_change(&scores, 0.45), Some(2_000));
        // 同一个人换内容也会抖到 0.36，但没低到中位数的一半，不切。
        let scores = [(1_000, 0.6), (2_000, 0.36), (3_000, 0.62)];
        assert_eq!(pick_change(&scores, 0.45), None);
        // 同一句话里起伏再大也不切。
        let scores = [(1_000, 0.8), (2_000, 0.62)];
        assert_eq!(pick_change(&scores, 0.45), None);
        // 不同的人连在一起时低谷是一段；取最早那头，晚切会吃掉下一个人的开头。
        let scores = [
            (1_000, 0.6),
            (2_000, 0.16),
            (3_000, 0.12),
            (4_000, 0.17),
            (5_000, 0.6),
            (6_000, 0.58),
            (7_000, 0.62),
        ];
        assert_eq!(pick_change(&scores, 0.45), Some(2_000));
        assert_eq!(pick_change(&[], 0.45), None);
    }
}
