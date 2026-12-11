//! 本地录音：会议中把两路 16 kHz 音频各写一个 WAV，会后混成单声道并压成 AAC。
//!
//! 录音只留在本机（`recordings` 目录与会议文件夹），不参与云同步。
//! 参考实现：`huiyi/src/HuiYi.Core/AudioArchive.cs`、`Audio/Pcm16WavWriter.cs`。

use crate::asr::SAMPLE_RATE;
use crate::audio::{AudioFrame, AudioSource};
use crate::error::{CoreError, Result};
use crate::log;
use crate::session::{Session, SessionStore};
use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// RIFF 头固定 44 字节：PCM16、单声道。
const HEADER_BYTES: u32 = 44;

fn wav_header(data_bytes: u32, sample_rate: u32) -> [u8; 44] {
    let mut header = [0u8; 44];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&HEADER_BYTES.saturating_add(data_bytes).to_le_bytes());
    header[8..12].copy_from_slice(b"WAVE");
    header[12..16].copy_from_slice(b"fmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&1u16.to_le_bytes());
    header[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    header[28..32].copy_from_slice(&(sample_rate * 2).to_le_bytes());
    header[32..34].copy_from_slice(&2u16.to_le_bytes());
    header[34..36].copy_from_slice(&16u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    header
}

/// 16 kHz 单声道 PCM16 WAV 写入器；`finish` 时把长度写回头部。
pub struct WavWriter {
    file: File,
    data_bytes: u64,
    finished: bool,
}

impl WavWriter {
    pub fn create(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                fs::create_dir_all(dir)?;
            }
        }
        let mut file = File::create(path)?;
        file.write_all(&wav_header(0, SAMPLE_RATE))?;
        Ok(Self {
            file,
            data_bytes: 0,
            finished: false,
        })
    }

    pub fn write(&mut self, samples: &[f32]) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        self.file.write_all(&bytes)?;
        self.data_bytes += bytes.len() as u64;
        Ok(())
    }

    pub fn data_bytes(&self) -> u64 {
        self.data_bytes
    }

    pub fn seconds(&self) -> f64 {
        self.data_bytes as f64 / 2.0 / SAMPLE_RATE as f64
    }

    pub fn finish(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        let size = self.data_bytes.min(u32::MAX as u64) as u32;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&wav_header(size, SAMPLE_RATE))?;
        self.file.flush()?;
        Ok(())
    }
}

impl Drop for WavWriter {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// 两路录音（电脑声音与麦克风）写进 `dir`，文件名为 `<id>.wav` 与 `<id>-mic.wav`。
pub struct Recorder {
    writers: [Option<WavWriter>; 2],
    paths: [Option<PathBuf>; 2],
}

impl Recorder {
    pub fn create(dir: &Path, id: &str) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let system = dir.join(format!("{id}.wav"));
        let mic = dir.join(format!("{id}-mic.wav"));
        Ok(Self {
            writers: [
                Some(WavWriter::create(&system)?),
                Some(WavWriter::create(&mic)?),
            ],
            paths: [Some(system), Some(mic)],
        })
    }

    /// 写一帧；写失败时放弃这一路，不影响会议继续。
    pub fn write(&mut self, frame: &AudioFrame) {
        let index = index_of(frame.source);
        let Some(writer) = self.writers[index].as_mut() else {
            return;
        };
        if let Err(error) = writer.write(&frame.samples) {
            log::debug(format!("record: 写入失败 ({error})，这一路停止录音"));
            self.writers[index] = None;
            if let Some(path) = self.paths[index].take() {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// 关掉文件；没有声音的那一路直接删除。返回留下来的路径。
    pub fn finish(&mut self) -> Vec<PathBuf> {
        let mut kept = Vec::new();
        for channel in 0..2 {
            let Some(mut writer) = self.writers[channel].take() else {
                continue;
            };
            let empty = writer.data_bytes() == 0;
            let _ = writer.finish();
            drop(writer);
            let Some(path) = self.paths[channel].take() else {
                continue;
            };
            if empty {
                let _ = fs::remove_file(&path);
            } else {
                kept.push(path);
            }
        }
        kept
    }

    /// 录音已经写了多少秒。
    pub fn seconds(&self) -> f64 {
        self.writers
            .iter()
            .flatten()
            .map(WavWriter::seconds)
            .fold(0.0, f64::max)
    }
}

fn index_of(source: AudioSource) -> usize {
    match source {
        AudioSource::System => 0,
        AudioSource::Mic => 1,
    }
}

/// 读取单声道 PCM16 WAV；多声道按平均混成单声道。
pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32)> {
    let bytes = fs::read(path)?;
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(CoreError::Message(format!(
            "不是 WAV 文件：{}",
            path.display()
        )));
    }
    let mut format = 1u16;
    let mut channels = 1usize;
    let mut sample_rate = SAMPLE_RATE;
    let mut bits = 16u16;
    let mut data: Option<&[u8]> = None;
    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
            as usize;
        let body = at + 8;
        let end = body.saturating_add(size).min(bytes.len());
        match id {
            b"fmt " if size >= 16 => {
                format = u16::from_le_bytes([bytes[body], bytes[body + 1]]);
                channels = (u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]) as usize).max(1);
                sample_rate = u32::from_le_bytes([
                    bytes[body + 4],
                    bytes[body + 5],
                    bytes[body + 6],
                    bytes[body + 7],
                ]);
                bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
            }
            b"data" => data = Some(&bytes[body..end]),
            _ => {}
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    let Some(data) = data else {
        return Err(CoreError::Message(format!(
            "WAV 里没有音频数据：{}",
            path.display()
        )));
    };
    if (format != 1 && format != 0xFFFE) || bits != 16 {
        return Err(CoreError::Message(format!(
            "只支持 16 位 PCM WAV：{}",
            path.display()
        )));
    }
    let mut samples = Vec::with_capacity(data.len() / 2 / channels);
    for frame in data.chunks_exact(2 * channels) {
        let mut sum = 0.0f32;
        for channel in 0..channels {
            let offset = channel * 2;
            let value = i16::from_le_bytes([frame[offset], frame[offset + 1]]);
            sum += value as f32 / 32768.0;
        }
        samples.push(sum / channels as f32);
    }
    Ok((samples, sample_rate))
}

/// 把两路 WAV 混成一条单声道 PCM16；只有一个文件时直接复制。
///
/// 相加后限到 ±0.98，避免两路同时大声时削波爆音。
pub fn mix_wavs(inputs: &[PathBuf], output: &Path) -> Result<bool> {
    let existing: Vec<&PathBuf> = inputs.iter().filter(|path| path.is_file()).collect();
    if existing.is_empty() {
        return Ok(false);
    }
    if existing.len() == 1 {
        fs::copy(existing[0], output)?;
        return Ok(true);
    }
    let mut tracks: Vec<Vec<f32>> = Vec::new();
    for path in &existing {
        let (samples, rate) = read_wav(path)?;
        tracks.push(crate::asr::to_16k(samples, rate));
    }
    let length = tracks.iter().map(Vec::len).max().unwrap_or(0);
    if length == 0 {
        return Ok(false);
    }
    let mut mixed = vec![0.0f32; length];
    for track in &tracks {
        for (index, sample) in track.iter().enumerate() {
            let sum = mixed[index] + sample;
            mixed[index] = sum.clamp(-0.98, 0.98);
        }
    }
    let mut writer = WavWriter::create(output)?;
    writer.write(&mixed)?;
    writer.finish()?;
    Ok(writer.data_bytes() > 0)
}

/// 会后归档：两路录音混成 `audio.wav`，再压成 `audio.m4a`（失败就保留 WAV）。
pub fn archive(folder: &Path, inputs: &[PathBuf]) -> Result<Option<PathBuf>> {
    fs::create_dir_all(folder)?;
    let temp = folder.join("audio.tmp.wav");
    if !mix_wavs(inputs, &temp)? {
        let _ = fs::remove_file(&temp);
        return Ok(None);
    }
    let wav = folder.join("audio.wav");
    fs::rename(&temp, &wav)?;
    if let Some(m4a) = encode_aac(&wav, &folder.join("audio.m4a")) {
        let _ = fs::remove_file(&wav);
        return Ok(Some(m4a));
    }
    Ok(Some(wav))
}

/// macOS 自带 afconvert；没有时退回 ffmpeg。压缩失败返回 None，调用方保留 WAV。
fn encode_aac(wav: &Path, m4a: &Path) -> Option<PathBuf> {
    if m4a.is_file() {
        let _ = fs::remove_file(m4a);
    }
    let attempts: [(&str, Vec<String>); 2] = [
        (
            "afconvert",
            vec![
                "-f".into(),
                "m4af".into(),
                "-d".into(),
                "aac".into(),
                "-b".into(),
                "48000".into(),
                wav.to_string_lossy().into_owned(),
                m4a.to_string_lossy().into_owned(),
            ],
        ),
        (
            "ffmpeg",
            vec![
                "-v".into(),
                "error".into(),
                "-y".into(),
                "-i".into(),
                wav.to_string_lossy().into_owned(),
                "-ac".into(),
                "1".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "48k".into(),
                m4a.to_string_lossy().into_owned(),
            ],
        ),
    ];
    for (program, args) in attempts {
        let ok = std::process::Command::new(program)
            .args(&args)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if ok {
            let large_enough = fs::metadata(m4a)
                .map(|meta| meta.len() > 1024)
                .unwrap_or(false);
            if large_enough {
                return Some(m4a.to_path_buf());
            }
        }
        let _ = fs::remove_file(m4a);
    }
    log::debug("record: AAC 归档失败，保留 WAV");
    None
}

/// 会议文件夹里的本地音频，优先 m4a。
pub fn find_audio(folder: &Path) -> Option<PathBuf> {
    for name in ["audio.m4a", "audio.wav"] {
        let path = folder.join(name);
        if fs::metadata(&path)
            .map(|meta| meta.len() > HEADER_BYTES as u64)
            .unwrap_or(false)
        {
            return Some(path);
        }
    }
    None
}

/// 读出可以播放的 16 kHz PCM；m4a 先解码到 `cache` 里再读，避免每次点句都解码。
pub fn audio_pcm(path: &Path, cache: &Path) -> Result<(Vec<f32>, u32)> {
    let is_wav = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("wav"))
        .unwrap_or(false);
    if is_wav {
        return read_wav(path);
    }
    fs::create_dir_all(cache)?;
    let decoded = cache_path(cache, path);
    if !decoded.is_file() {
        crate::import::decode_to_wav(path, &decoded)?;
    }
    read_wav(&decoded)
}

/// 解码缓存的文件名带上会议目录：不同会议的 `audio.m4a` 可能同名同大小，
/// 只按文件名和体积做键会把两场会议的音频混在一起。
fn cache_path(cache: &Path, path: &Path) -> PathBuf {
    let folder = path
        .parent()
        .and_then(|parent| parent.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "audio".into());
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "audio".into());
    let size = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    cache.join(format!("{folder}-{stem}-{size}.wav"))
}

/// 删掉这场会议解码出来的缓存 WAV。
fn remove_decode_cache(session_id: &str) {
    let cache = crate::paths::paths().local.join("cache").join("audio");
    let Ok(entries) = fs::read_dir(&cache) else {
        return;
    };
    let prefix = format!("{session_id}-");
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// 删掉超过保留天数的本地录音；`days <= 0` 表示不清理。
pub fn prune(store: &SessionStore, days: i32) -> usize {
    if days <= 0 {
        return 0;
    }
    let Some(cutoff) = SystemTime::now().checked_sub(Duration::from_secs(days as u64 * 86_400))
    else {
        return 0;
    };
    let sessions: Vec<Session> = store.all().to_vec();
    let mut pruned = 0;
    for mut session in sessions {
        if !session.has_audio {
            continue;
        }
        let folder = store.folder(&session.id);
        let Some(audio) = find_audio(&folder) else {
            continue;
        };
        let old = fs::metadata(&audio)
            .and_then(|meta| meta.modified())
            .map(|modified| modified < cutoff)
            .unwrap_or(false);
        if !old {
            continue;
        }
        let _ = fs::remove_file(&audio);
        remove_decode_cache(&session.id);
        session.has_audio = false;
        if store.save(&session).is_ok() {
            pruned += 1;
        }
    }
    if pruned > 0 {
        log::debug(format!("record: 清理 {pruned} 条超过 {days} 天的录音"));
    }
    pruned
}

/// 删除一次会议留下的临时录音。
pub fn discard(paths: &[PathBuf]) {
    for path in paths {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn tone(samples: usize, value: f32) -> Vec<f32> {
        vec![value; samples]
    }

    #[test]
    fn wav_round_trips_samples_and_rate() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let mut writer = WavWriter::create(&path).unwrap();
        writer.write(&tone(1600, 0.5)).unwrap();
        writer.finish().unwrap();
        assert_eq!(writer.data_bytes(), 3200);

        let (samples, rate) = read_wav(&path).unwrap();
        assert_eq!(rate, SAMPLE_RATE);
        assert_eq!(samples.len(), 1600);
        assert!((samples[0] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn mixing_two_tracks_adds_and_clamps() {
        let dir = tempdir().unwrap();
        let left = dir.path().join("left.wav");
        let right = dir.path().join("right.wav");
        let mut writer = WavWriter::create(&left).unwrap();
        writer.write(&tone(160, 0.4)).unwrap();
        writer.finish().unwrap();
        let mut writer = WavWriter::create(&right).unwrap();
        writer.write(&tone(80, 0.7)).unwrap();
        writer.finish().unwrap();

        let out = dir.path().join("mix.wav");
        assert!(mix_wavs(&[left, right], &out).unwrap());
        let (samples, _) = read_wav(&out).unwrap();
        assert_eq!(samples.len(), 160);
        // 两路相加后限幅到 0.98；右路结束后只剩左路。
        assert!((samples[0] - 0.98).abs() < 1e-3);
        assert!((samples[150] - 0.4).abs() < 1e-3);
    }

    #[test]
    fn recorder_drops_silent_channels() {
        let dir = tempdir().unwrap();
        let mut recorder = Recorder::create(dir.path(), "20261208-090000-abcd").unwrap();
        recorder.write(&AudioFrame::new(AudioSource::System, tone(160, 0.2), 0.0));
        let kept = recorder.finish();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].to_string_lossy().ends_with(".wav"));
        assert!(!kept[0].to_string_lossy().contains("-mic"));
    }

    #[test]
    fn archive_mixes_into_session_folder() {
        let dir = tempdir().unwrap();
        let recordings = dir.path().join("recordings");
        let mut recorder = Recorder::create(&recordings, "abc").unwrap();
        recorder.write(&AudioFrame::new(AudioSource::System, tone(3200, 0.1), 0.0));
        recorder.write(&AudioFrame::new(AudioSource::Mic, tone(3200, 0.05), 0.0));
        let kept = recorder.finish();
        let folder = dir.path().join("session");
        let archived = archive(&folder, &kept).unwrap().expect("应当归档");
        assert!(archived.is_file());
        assert!(find_audio(&folder).is_some());
        let (samples, rate) = audio_pcm(&archived, &dir.path().join("cache")).unwrap();
        assert_eq!(rate, SAMPLE_RATE);
        assert_eq!(samples.len(), 3200);
    }

    #[test]
    fn m4a_archive_is_decodable_for_playback() {
        let dir = tempdir().unwrap();
        let wav = dir.path().join("audio.wav");
        let mut writer = WavWriter::create(&wav).unwrap();
        writer.write(&tone(16_000, 0.3)).unwrap();
        writer.finish().unwrap();
        // 没有 AAC 编码器（afconvert/ffmpeg）时跳过这一项。
        let Some(m4a) = encode_aac(&wav, &dir.path().join("audio.m4a")) else {
            return;
        };
        let (samples, rate) = audio_pcm(&m4a, &dir.path().join("cache")).unwrap();
        assert_eq!(rate, SAMPLE_RATE);
        // AAC 会加一点编码前后的填充，长度允许差 0.1 秒左右。
        assert!(
            (samples.len() as i64 - 16_000).abs() < 2_400,
            "解出 {} 个样本",
            samples.len()
        );
        assert!(samples.iter().any(|value| value.abs() > 0.05));
    }

    #[test]
    fn decode_cache_is_scoped_to_the_meeting_folder() {
        let a = Path::new("/Sessions/20200101-090000-aaaa/audio.m4a");
        let b = Path::new("/Sessions/20200101-100000-bbbb/audio.m4a");
        let cache = Path::new("/tmp/cache");
        // 同名同大小（这里都不存在，体积按 0 算）也不能共用一份缓存。
        assert_ne!(cache_path(cache, a), cache_path(cache, b));
        assert!(cache_path(cache, a)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("20200101-090000-aaaa-audio"));
    }

    #[test]
    fn prune_removes_audio_and_clears_flag() {
        let dir = tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("Sessions")).unwrap();
        let mut session = Session::new("20200101-090000-aaaa", "旧会议", chrono::Utc::now());
        session.has_audio = true;
        store.save(&session).unwrap();
        let folder = store.folder(&session.id);
        let wav = folder.join("audio.wav");
        let mut writer = WavWriter::create(&wav).unwrap();
        writer.write(&tone(160, 0.2)).unwrap();
        writer.finish().unwrap();
        // 把文件改成 10 天前。
        let old = SystemTime::now() - Duration::from_secs(10 * 86_400);
        filetime(&wav, old);

        let reopened = SessionStore::open(dir.path().join("Sessions")).unwrap();
        assert_eq!(prune(&reopened, 5), 1);
        let reloaded = SessionStore::open(dir.path().join("Sessions")).unwrap();
        assert_eq!(reloaded.get(&session.id).unwrap().has_audio, false);
        assert!(find_audio(&folder).is_none());
        assert_eq!(prune(&reloaded, 0), 0);
    }

    #[cfg(unix)]
    fn filetime(path: &Path, time: SystemTime) {
        let seconds = time
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let status = std::process::Command::new("touch")
            .arg("-t")
            .arg(
                chrono::DateTime::from_timestamp(seconds, 0)
                    .unwrap()
                    .format("%Y%m%d%H%M")
                    .to_string(),
            )
            .arg(path)
            .status();
        assert!(status.map(|status| status.success()).unwrap_or(false));
    }

    #[cfg(not(unix))]
    fn filetime(_path: &Path, _time: SystemTime) {}
}
