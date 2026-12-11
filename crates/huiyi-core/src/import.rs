//! 媒体导入：把音频/视频解码成 16 kHz 单声道，再用离线识别生成一场会议记录。
//!
//! 解码优先 ffmpeg（能读视频容器），没有时用 macOS 自带的 afconvert（只支持音频）。
//! 参考实现：`huiyi/src/HuiYi.Core/Speech/MediaImport.cs`。

use crate::asr::{to_16k, SAMPLE_RATE};
use crate::audio::{AudioFrame, AudioSource};
use crate::error::{CoreError, Result};
use crate::listen::{HeardLine, ListenEngine, ListenEvent};
use crate::log;
use crate::models::{AsrModel, ModelStore};
use crate::record;
use crate::session::{Session, SessionStore, TranscriptLine};
use chrono::{Duration as ChronoDuration, Utc};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// 导入时按 100 ms 一块送入，和实时收听一致。
const CHUNK: usize = SAMPLE_RATE as usize / 10;

/// 可以拖进窗口的文件类型（仅用于界面提示；实际以解码器为准）。
pub const MEDIA_EXTENSIONS: [&str; 14] = [
    "wav", "mp3", "m4a", "aac", "flac", "ogg", "opus", "wma", "mp4", "mov", "mkv", "webm", "avi",
    "wmv",
];

#[derive(Clone, Debug)]
pub struct ImportOptions {
    pub model: AsrModel,
    pub threads: usize,
    /// `None` 表示自动识别语言。
    pub language: Option<String>,
    /// 是否把解码后的音频归档进会议文件夹。
    pub keep_audio: bool,
    /// 标题；默认用文件名。
    pub title: Option<String>,
    /// 是否按声音分人。
    pub speaker_voices: bool,
    /// 是否应用词库纠正。
    pub glossary: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            model: AsrModel::SenseVoice,
            threads: 4,
            language: None,
            keep_audio: true,
            title: None,
            speaker_voices: true,
            glossary: true,
        }
    }
}

/// 导入一个媒体文件，返回已经保存到会议库的记录。
pub fn import(store: &SessionStore, input: &Path, options: &ImportOptions) -> Result<Session> {
    import_with(store, input, options, &mut |_| {}, &AtomicBool::new(false))
}

/// 带进度（0–1）的导入；进度只按已送入识别的时间估算。
/// `cancelled` 置位后在下一个检查点停下，临时文件清掉，不写入会议库。
pub fn import_with(
    store: &SessionStore,
    input: &Path,
    options: &ImportOptions,
    on_progress: &mut dyn FnMut(f64),
    cancelled: &AtomicBool,
) -> Result<Session> {
    check_cancelled(cancelled)?;
    if !input.is_file() {
        return Err(CoreError::Message(format!(
            "找不到文件：{}",
            input.display()
        )));
    }
    let models = ModelStore::from_paths();
    if !models.is_ready(options.model) {
        return Err(CoreError::Message(format!(
            "{} 的本地模型尚未下载，请先运行 huiyi-cli models 或在设置里下载",
            options.model.display_name()
        )));
    }
    let now = Utc::now();
    let mut id = Session::new_live_id(now);
    while store.get(&id).is_some() {
        id.push('b');
    }
    let work = std::env::temp_dir().join(format!("huiyi-import-{id}"));
    fs::create_dir_all(&work)?;
    let result = import_into(
        store, &models, input, options, &id, &work, now, on_progress, cancelled,
    );
    if let Err(error) = fs::remove_dir_all(&work) {
        log::debug(format!("import: 清理临时目录失败 ({error})"));
    }
    result
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(CoreError::Message("导入已取消".into()));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn import_into(
    store: &SessionStore,
    models: &ModelStore,
    input: &Path,
    options: &ImportOptions,
    id: &str,
    work: &Path,
    now: chrono::DateTime<Utc>,
    on_progress: &mut dyn FnMut(f64),
    cancelled: &AtomicBool,
) -> Result<Session> {
    let wav = work.join("audio.wav");
    decode_to_wav(input, &wav)?;
    check_cancelled(cancelled)?;
    let (samples, rate) = record::read_wav(&wav)?;
    let samples = to_16k(samples, rate);
    if samples.len() < SAMPLE_RATE as usize / 2 {
        return Err(CoreError::Message("文件太短，没有可识别的音轨".into()));
    }
    let seconds = samples.len() as f64 / SAMPLE_RATE as f64;

    let mut listen = ListenEngine::create_with(
        models,
        options.model,
        options.threads,
        options
            .language
            .as_deref()
            .filter(|code| !code.is_empty() && !code.eq_ignore_ascii_case("auto")),
        options.speaker_voices,
        options.glossary,
    )?;
    let mut heard: Vec<HeardLine> = Vec::new();
    let mut fed = 0usize;
    for chunk in samples.chunks(CHUNK) {
        check_cancelled(cancelled)?;
        let frame = AudioFrame::new(
            AudioSource::System,
            chunk.to_vec(),
            fed as f64 / SAMPLE_RATE as f64,
        );
        listen.push(&frame);
        fed += chunk.len();
        collect(&listen, &mut heard);
        on_progress((fed as f64 / SAMPLE_RATE as f64 / seconds).min(0.99));
    }
    listen.finish();
    collect(&listen, &mut heard);
    check_cancelled(cancelled)?;
    if heard.is_empty() {
        return Err(CoreError::Message("文件中未识别到语音".into()));
    }

    let title = options.title.clone().unwrap_or_else(|| {
        input
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "导入的会议".into())
    });
    let mut session = Session::new(id, title, now);
    session.renamed = Some(true);
    session.ended_at = Some(now + ChronoDuration::milliseconds((seconds * 1000.0) as i64));
    session.lines = heard
        .iter()
        .map(|line| TranscriptLine {
            id: new_line_id(),
            t: round2(line.start),
            speaker: "them".into(),
            src: line.text.clone(),
            src_lang: line.lang.clone(),
            dst_lang: "zh-CN".into(),
            voice: line.voice,
            end: Some(round2(line.end)),
            fixes: if line.fixes.is_empty() {
                None
            } else {
                Some(line.fixes.clone())
            },
            ..TranscriptLine::default()
        })
        .collect();
    session
        .lines
        .sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    store.save(&session)?;

    if options.keep_audio {
        let folder = store.folder(&session.id);
        if let Some(audio) = record::archive(&folder, std::slice::from_ref(&wav))? {
            log::debug(format!("import: 音频已归档 {}", audio.display()));
            session.has_audio = true;
            store.save(&session)?;
        }
    }
    on_progress(1.0);
    Ok(session)
}

fn collect(listen: &ListenEngine, heard: &mut Vec<HeardLine>) {
    for event in listen.drain() {
        if let ListenEvent::Final(line) = event {
            heard.push(line);
        }
    }
}

/// 解码任意音频/视频为 16 kHz 单声道 PCM16 WAV。
pub fn decode_to_wav(input: &Path, output: &Path) -> Result<()> {
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let attempts: [(&str, Vec<String>); 2] = [
        (
            "ffmpeg",
            vec![
                "-v".into(),
                "error".into(),
                "-y".into(),
                "-i".into(),
                input.to_string_lossy().into_owned(),
                "-vn".into(),
                "-ac".into(),
                "1".into(),
                "-ar".into(),
                SAMPLE_RATE.to_string(),
                "-c:a".into(),
                "pcm_s16le".into(),
                output.to_string_lossy().into_owned(),
            ],
        ),
        (
            "afconvert",
            vec![
                "-f".into(),
                "WAVE".into(),
                "-d".into(),
                format!("LEI16@{SAMPLE_RATE}"),
                "-c".into(),
                "1".into(),
                input.to_string_lossy().into_owned(),
                output.to_string_lossy().into_owned(),
            ],
        ),
    ];
    let mut notes: Vec<String> = Vec::new();
    for (program, args) in attempts {
        match std::process::Command::new(program).args(&args).output() {
            Ok(result) if result.status.success() && output.is_file() => {
                let size = fs::metadata(output).map(|meta| meta.len()).unwrap_or(0);
                if size > 44 {
                    return Ok(());
                }
                notes.push(format!("{program} 没有输出音频"));
            }
            Ok(result) => {
                let stderr = String::from_utf8_lossy(&result.stderr);
                let message = stderr.trim().lines().last().unwrap_or("").to_string();
                notes.push(if message.is_empty() {
                    format!("{program} 失败")
                } else {
                    format!("{program} 失败：{message}")
                });
            }
            Err(error) => notes.push(format!("{program} 不可用（{error}）")),
        }
    }
    Err(CoreError::Message(format!(
        "无法解码这个文件（{}）。安装 ffmpeg 后可以支持更多格式。",
        notes.join("；")
    )))
}

/// 给界面用：这个扩展名能不能导入。
pub fn is_media(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            MEDIA_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
        .unwrap_or(false)
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn new_line_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

/// 临时目录里的一次导入；测试与诊断用。
pub fn work_dir(id: &str) -> PathBuf {
    std::env::temp_dir().join(format!("huiyi-import-{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_extensions_are_recognized() {
        assert!(is_media(Path::new("a.MP4")));
        assert!(is_media(Path::new("/tmp/录音.wav")));
        assert!(!is_media(Path::new("notes.txt")));
        assert!(!is_media(Path::new("noext")));
    }

    #[test]
    fn missing_file_is_reported_before_touching_models() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("Sessions")).unwrap();
        let error = import(
            &store,
            Path::new("/tmp/huiyi-no-such-file.mp4"),
            &ImportOptions::default(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("找不到文件"), "{error}");
    }

    #[test]
    fn cancelled_import_stops_before_touching_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("Sessions")).unwrap();
        let cancelled = AtomicBool::new(true);
        let error = import_with(
            &store,
            Path::new("/tmp/huiyi-no-such-file.mp4"),
            &ImportOptions::default(),
            &mut |_| {},
            &cancelled,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("导入已取消"), "{error}");
    }

    #[test]
    fn line_ids_are_twelve_hex_digits() {
        let id = new_line_id();
        assert_eq!(id.len(), 12);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
