//! 会后整场重新分人：pyannote 分段找出整场里的每一次换人，CAM++ 声纹整场聚类，
//! 比在线逐句分人更准；两人连着说、VAD 并成一句的，按换人点切开后重新识别。
//! 参考实现：`huiyi/src/HuiYi.Core/Rediarizer.cs`。

use crate::asr::SAMPLE_RATE;
use crate::error::{CoreError, Result};
use crate::glossary::Glossary;
use crate::models::ModelStore;
use crate::session::{new_line_id, TranscriptLine};
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig,
    OfflineSpeakerSegmentationModelConfig, OfflineSpeakerSegmentationPyannoteModelConfig,
    SpeakerEmbeddingExtractorConfig,
};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// 一段被切开后至少要有的秒数；更短的并给相邻段。
const MIN_PART_SECONDS: f64 = 0.8;

/// 整场里的一个发言片段。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub start: f64,
    pub end: f64,
    pub speaker: i32,
}

/// 重新分人的结果，用来给界面一句提示。
#[derive(Clone, Copy, Debug, Default)]
pub struct Report {
    /// 整场认出来的人数。
    pub speakers: usize,
    /// 改了声纹编号的行数。
    pub changed: usize,
    /// 因为两个人连着说被切开、重新识别的行数。
    pub split: usize,
}

/// 离线跑整场分人，返回按时间排好的发言片段。
pub fn turns(store: &ModelStore, samples: &[f32], speakers: Option<usize>) -> Result<Vec<Turn>> {
    if !store.is_speaker_ready() {
        return Err(CoreError::Message("声纹模型尚未下载".into()));
    }
    if !store.is_diarization_ready() {
        return Err(CoreError::Message("整场分人模型尚未下载".into()));
    }
    let config = OfflineSpeakerDiarizationConfig {
        segmentation: OfflineSpeakerSegmentationModelConfig {
            pyannote: OfflineSpeakerSegmentationPyannoteModelConfig {
                model: Some(
                    store
                        .segmentation_model_path()
                        .to_string_lossy()
                        .into_owned(),
                ),
                window_shift_ratio: 0.1,
            },
            num_threads: 2,
            debug: false,
            provider: Some("cpu".into()),
        },
        embedding: SpeakerEmbeddingExtractorConfig {
            model: Some(store.speaker_model_path().to_string_lossy().into_owned()),
            num_threads: 2,
            debug: false,
            provider: Some("cpu".into()),
        },
        clustering: FastClusteringConfig {
            // 在线数出来的人数是个好线索；没有就按相似度阈值聚类。
            num_clusters: match speakers {
                Some(count) if count >= 2 => count as i32,
                _ => -1,
            },
            threshold: 0.6,
            compute_confidence: false,
        },
        min_duration_on: 0.3,
        min_duration_off: 0.5,
    };
    let diarizer = OfflineSpeakerDiarization::create(&config)
        .ok_or_else(|| CoreError::Message("整场分人模型无法加载".into()))?;
    let result = diarizer
        .process(samples)
        .ok_or_else(|| CoreError::Message("整场分人失败".into()))?;
    Ok(result
        .sort_by_start_time()
        .into_iter()
        .map(|segment| Turn {
            start: segment.start as f64,
            end: segment.end as f64,
            speaker: segment.speaker,
        })
        .collect())
}

/// 整场片段与逐字稿的对齐结果。
struct Mapping {
    /// 逐字稿行 id → 整场片段里的说话人。
    found: HashMap<String, i32>,
    /// 整场说话人 → 沿用在线编号（或新编号）。
    voice_of: HashMap<i32, i32>,
    speakers: usize,
    changed: usize,
}

/// 把整场片段对回逐字稿：一行取重叠最多的那个人；
/// 整场说话人优先沿用在线编号，名字与顺序不会乱，没对上的给新编号。
fn map_lines(turns: &[Turn], lines: &[TranscriptLine]) -> Mapping {
    let theirs: Vec<&TranscriptLine> = lines
        .iter()
        .filter(|line| line.speaker == "them")
        .collect();
    let mut found: HashMap<String, i32> = HashMap::new();
    for line in &theirs {
        let end = line.end.unwrap_or(line.t + 3.0);
        let mut overlap: HashMap<i32, f64> = HashMap::new();
        for turn in turns {
            let shared = end.min(turn.end) - line.t.max(turn.start);
            if shared > 0.0 {
                *overlap.entry(turn.speaker).or_default() += shared;
            }
        }
        if let Some((speaker, _)) = overlap
            .into_iter()
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
        {
            found.insert(line.id.clone(), speaker);
        }
    }

    // 一致时长越长的组合越可信，一对一映射。
    let mut agree: Vec<((i32, i32), f64)> = Vec::new();
    let mut duration: HashMap<(i32, i32), f64> = HashMap::new();
    for line in &theirs {
        let (Some(live), Some(speaker)) = (line.voice, found.get(&line.id).copied()) else {
            continue;
        };
        *duration.entry((speaker, live)).or_default() +=
            line.end.unwrap_or(line.t + 3.0) - line.t;
    }
    agree.extend(duration);
    agree.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));
    let mut voice_of: HashMap<i32, i32> = HashMap::new();
    let mut used: HashSet<i32> = HashSet::new();
    for ((speaker, live), _) in agree {
        if voice_of.contains_key(&speaker) || used.contains(&live) {
            continue;
        }
        voice_of.insert(speaker, live);
        used.insert(live);
    }
    let mut next = lines.iter().filter_map(|line| line.voice).max().unwrap_or(-1) + 1;
    let mut speakers: Vec<i32> = found.values().copied().collect::<HashSet<_>>().into_iter().collect();
    speakers.sort_unstable();
    for speaker in &speakers {
        if !voice_of.contains_key(speaker) {
            voice_of.insert(*speaker, next);
            next += 1;
        }
    }

    let changed = theirs
        .iter()
        .filter(|line| {
            found
                .get(&line.id)
                .and_then(|speaker| voice_of.get(speaker))
                .map(|voice| Some(*voice) != line.voice)
                .unwrap_or(false)
        })
        .count();
    Mapping {
        found,
        voice_of,
        speakers: speakers.len(),
        changed,
    }
}

/// 一行里如果有多次明显换人，按换人点切成几段。
fn split_parts(line: &TranscriptLine, turns: &[Turn]) -> Option<Vec<(f64, f64, i32)>> {
    let start = line.t;
    let end = line.end.unwrap_or(line.t + 3.0);
    if end - start < MIN_PART_SECONDS * 2.0 {
        return None;
    }
    let mut parts: Vec<(f64, f64, i32)> = Vec::new();
    for turn in turns {
        let to = turn.end.min(end);
        // 整场片段会重叠（抢话、语气词），重叠部分切给后一个说话人。
        let from = turn
            .start
            .max(start)
            .max(parts.last().map(|last| last.1).unwrap_or(0.0));
        if to - from <= 0.1 {
            continue;
        }
        match parts.last_mut() {
            Some(last) if last.2 == turn.speaker => last.1 = last.1.max(to),
            _ => parts.push((from, to, turn.speaker)),
        }
    }
    if parts.len() < 2 {
        return None;
    }
    // 片段之间的空隙归前一段，别把字丢掉。
    for index in 1..parts.len() {
        if parts[index].0 > parts[index - 1].1 {
            parts[index - 1].1 = parts[index].0;
        }
    }
    if let Some(first) = parts.first_mut() {
        first.0 = start;
    }
    if let Some(last) = parts.last_mut() {
        last.1 = end;
    }
    // 太短的段（插话、语气词）并给相邻段。
    while parts.len() > 1 {
        let Some(index) = parts
            .iter()
            .position(|part| part.1 - part.0 < MIN_PART_SECONDS)
        else {
            break;
        };
        if index == 0 {
            let start = parts[0].0;
            parts[1].0 = start;
            parts.remove(0);
        } else {
            let end = parts[index].1;
            parts[index - 1].1 = end;
            parts.remove(index);
        }
    }
    // 并掉插话后，原本被隔开的同一个人可能又挨在一起。
    parts.dedup_by(|later, earlier| {
        if later.2 == earlier.2 {
            earlier.1 = later.1;
            true
        } else {
            false
        }
    });
    (parts.len() >= 2).then_some(parts)
}

/// 整场重新分人：重标发言人；两人连着说的句子切开后重新识别。
///
/// `recognize` 把一段 16 kHz 样本变成（文字，语言）；`glossary` 给出时对切开的
/// 新句子重做词库纠正（整行原样保留的行不动，会中已经纠过）。
pub fn run(
    store: &ModelStore,
    samples: &[f32],
    lines: &[TranscriptLine],
    glossary: Option<&Glossary>,
    recognize: &mut dyn FnMut(&[f32]) -> (String, String),
) -> Result<(Vec<TranscriptLine>, Report)> {
    let live: HashSet<i32> = lines
        .iter()
        .filter(|line| line.speaker == "them")
        .filter_map(|line| line.voice)
        .collect();
    let hint = (live.len() >= 2).then_some(live.len());
    let turns = turns(store, samples, hint)?;
    if turns.is_empty() {
        return Err(CoreError::Message("整场分人没有找到发言片段".into()));
    }
    let mapping = map_lines(&turns, lines);
    let (out, split) = rebuild(lines, &turns, &mapping, samples, glossary, recognize);
    Ok((
        out,
        Report {
            speakers: mapping.speakers,
            changed: mapping.changed,
            split,
        },
    ))
}

/// 按整场结果重写逐字稿：改声纹编号，两人连着的句子切开重识别。
///
/// 切开要认账：只切出一段时说明重识别没成功，原行必须原样留着，
/// 否则逐字稿里会多出重复内容。
fn rebuild(
    lines: &[TranscriptLine],
    turns: &[Turn],
    mapping: &Mapping,
    samples: &[f32],
    glossary: Option<&Glossary>,
    recognize: &mut dyn FnMut(&[f32]) -> (String, String),
) -> (Vec<TranscriptLine>, usize) {
    let rate = SAMPLE_RATE as f64;
    let mut out = Vec::with_capacity(lines.len());
    let mut split = 0;
    for line in lines {
        if line.speaker != "them" {
            out.push(line.clone());
            continue;
        }
        if let Some(parts) = split_parts(line, turns) {
            let mut made: Vec<TranscriptLine> = Vec::with_capacity(parts.len());
            for (start_at, to, speaker) in parts {
                let from = (start_at * rate) as usize;
                let until = ((to * rate) as usize).min(samples.len());
                if from >= until {
                    continue;
                }
                let (text, lang) = recognize(&samples[from..until]);
                let (text, fixes) = match glossary {
                    Some(glossary) => glossary.apply(&text),
                    None => (text, Vec::new()),
                };
                if text.trim().is_empty() {
                    continue;
                }
                made.push(TranscriptLine {
                    id: new_line_id(),
                    t: round2(start_at),
                    speaker: line.speaker.clone(),
                    src: text,
                    dst: None,
                    src_lang: if lang.is_empty() {
                        line.src_lang.clone()
                    } else {
                        lang
                    },
                    dst_lang: line.dst_lang.clone(),
                    voice: mapping.voice_of.get(&speaker).copied(),
                    end: Some(round2(until as f64 / rate)),
                    fixes: (!fixes.is_empty()).then_some(fixes),
                    starred: None,
                });
            }
            if made.len() >= 2 {
                // 标星跟着第一段走，用户标的重点不会丢。
                made[0].starred = line.starred;
                split += 1;
                out.extend(made);
                continue;
            }
        }
        let mut line = line.clone();
        if let Some(voice) = mapping
            .found
            .get(&line.id)
            .and_then(|speaker| mapping.voice_of.get(speaker))
        {
            line.voice = Some(*voice);
        }
        out.push(line);
    }
    (out, split)
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, t: f64, end: f64, voice: Option<i32>) -> TranscriptLine {
        TranscriptLine {
            id: id.into(),
            t,
            speaker: "them".into(),
            src: "x".into(),
            end: Some(end),
            voice,
            ..TranscriptLine::default()
        }
    }

    #[test]
    fn live_numbering_survives_when_agreement_is_strong() {
        // 在线：第一句 0 号、第二句 1 号；整场：a 说了前两句、b 说了最后一句。
        let lines = [
            line("l1", 0.0, 4.0, Some(0)),
            line("l2", 4.2, 8.0, Some(0)),
            line("l3", 8.2, 12.0, Some(1)),
        ];
        let turns = [
            Turn {
                start: 0.0,
                end: 8.0,
                speaker: 7,
            },
            Turn {
                start: 8.2,
                end: 12.0,
                speaker: 3,
            },
        ];
        let mapping = map_lines(&turns, &lines);
        assert_eq!(mapping.voice_of.get(&7), Some(&0));
        assert_eq!(mapping.voice_of.get(&3), Some(&1));
        assert_eq!(mapping.changed, 0);
        assert_eq!(mapping.speakers, 2);
    }

    #[test]
    fn a_voice_never_heard_live_gets_a_new_number() {
        // 整场分出来的两个人都没对到在线声纹（比如在线时声纹太短没算出来），依次给新编号。
        let lines = [line("l1", 0.0, 4.0, None), line("l2", 4.2, 8.0, None)];
        let turns = [
            Turn {
                start: 0.0,
                end: 4.0,
                speaker: 1,
            },
            Turn {
                start: 4.2,
                end: 8.0,
                speaker: 2,
            },
        ];
        let mapping = map_lines(&turns, &lines);
        assert_eq!(mapping.voice_of.get(&1), Some(&0));
        assert_eq!(mapping.voice_of.get(&2), Some(&1));
        assert_eq!(mapping.speakers, 2);
    }

    #[test]
    fn two_speakers_inside_one_line_are_split() {
        let line = line("l1", 0.0, 10.0, Some(0));
        let turns = [
            Turn {
                start: 0.0,
                end: 4.0,
                speaker: 0,
            },
            Turn {
                start: 4.0,
                end: 10.0,
                speaker: 1,
            },
        ];
        let parts = split_parts(&line, &turns).expect("应该切开");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], (0.0, 4.0, 0));
        assert_eq!(parts[1], (4.0, 10.0, 1));
    }

    #[test]
    fn a_short_backchannel_merges_into_the_neighbour() {
        let line = line("l1", 0.0, 10.0, Some(0));
        let turns = [
            Turn {
                start: 0.0,
                end: 4.0,
                speaker: 0,
            },
            Turn {
                start: 4.0,
                end: 4.4,
                speaker: 1,
            },
            Turn {
                start: 4.4,
                end: 10.0,
                speaker: 0,
            },
        ];
        // 并掉插话后，原本被隔开的同一个人可能又挨在一起。
        assert_eq!(split_parts(&line, &turns), None);
    }

    fn mapping() -> Mapping {
        let mut voice_of: HashMap<i32, i32> = HashMap::new();
        voice_of.insert(0, 0);
        voice_of.insert(1, 1);
        Mapping {
            found: HashMap::new(),
            voice_of,
            speakers: 2,
            changed: 0,
        }
    }

    fn split_turns() -> Vec<Turn> {
        vec![
            Turn {
                start: 0.0,
                end: 4.0,
                speaker: 0,
            },
            Turn {
                start: 4.0,
                end: 10.0,
                speaker: 1,
            },
        ]
    }

    #[test]
    fn a_split_that_yields_one_part_keeps_the_line_whole() {
        // 后一段重识别失败时只有一段可用：原行必须原样留着，不能多出重复内容。
        let lines = [line("l1", 0.0, 10.0, Some(0))];
        let samples = vec![0.1; 10 * SAMPLE_RATE as usize];
        let mut recognize = |pcm: &[f32]| {
            if pcm.len() < 4 * SAMPLE_RATE as usize {
                ("前半句".into(), "zh-CN".into())
            } else {
                (String::new(), String::new())
            }
        };
        let (out, split) = rebuild(
            &lines,
            &split_turns(),
            &mapping(),
            &samples,
            None,
            &mut recognize,
        );
        assert_eq!(split, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].src, "x");
        assert_eq!(out[0].id, "l1");
    }

    #[test]
    fn a_real_split_marks_both_parts_and_keeps_the_star() {
        let mut line = line("l1", 0.0, 10.0, Some(0));
        line.starred = Some(true);
        let samples = vec![0.1; 10 * SAMPLE_RATE as usize];
        let mut recognize = |pcm: &[f32]| {
            let label = if pcm.len() < 4 * SAMPLE_RATE as usize {
                "前半句"
            } else {
                "后半句"
            };
            (label.to_string(), "zh-CN".to_string())
        };
        let (out, split) = rebuild(
            std::slice::from_ref(&line),
            &split_turns(),
            &mapping(),
            &samples,
            None,
            &mut recognize,
        );
        assert_eq!(split, 1);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].voice, Some(0));
        assert_eq!(out[1].voice, Some(1));
        assert_eq!(out[0].starred, Some(true));
        assert_eq!(out[1].starred, None);
        assert!((out[1].t - 4.0).abs() < 0.01);
    }
}
