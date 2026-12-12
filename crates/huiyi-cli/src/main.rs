//! 会译命令行：不打开界面就能下载模型、对 WAV 做离线识别。
//!
//! 用法见 `huiyi-cli --help`。

use huiyi_core::asr::{read_wave_16k, Recognizer, SAMPLE_RATE};
use huiyi_core::audio::{AudioFrame, AudioSource};
use huiyi_core::export::{self, ExportFormat};
use huiyi_core::import::{self, ImportOptions};
use huiyi_core::interpret::{self, Speaker};
use huiyi_core::listen::{ChannelListener, ListenEngine, ListenEvent, SpeechSegment};
use huiyi_core::meeting::{MeetingController, MeetingEvent, MeetingOptions};
use huiyi_core::models::{files_for, AsrModel, ModelStore};
use huiyi_core::paths;
use huiyi_core::record::WavWriter;
use huiyi_core::settings::MeetingMode;
use huiyi_core::session::{SessionStore, TranscriptLine};
use huiyi_core::translate::{Kind, Translator};
use huiyi_core::tts;
use huiyi_core::vad::VadOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::Instant;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("错误：{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first() else {
        print_usage();
        return Ok(());
    };
    match command.as_str() {
        "models" => cmd_models(&args[1..]),
        "transcribe" | "asr" => cmd_transcribe(&args[1..]),
        "listen" => cmd_listen(&args[1..]),
        "meeting" => cmd_meeting(&args[1..]),
        "translate" => cmd_translate(&args[1..]),
        "import" => cmd_import(&args[1..]),
        "export" => cmd_export(&args[1..]),
        "rediarize" | "diarize" => cmd_rediarize(&args[1..]),
        "say" | "tts" => cmd_say(&args[1..]),
        "voices" => cmd_voices(),
        "interpret" => cmd_interpret(&args[1..]),
        "vad" | "segments" => cmd_vad(&args[1..]),
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        other => Err(format!("未知命令：{other}（用 --help 查看用法）")),
    }
}

fn print_usage() {
    println!(
        "会译命令行

用法：
  huiyi-cli models [--model <id>] [--official] [--check]
      下载并校验本地识别模型；--check 只检查不下载
  huiyi-cli transcribe <wav> [--model <id>] [--language <code>] [--threads <n>]
                      [--official] [--no-download] [--json]
      对 16 kHz 单声道 WAV 做离线识别
  huiyi-cli vad <wav> [--official] [--no-download] [--json]
      用 Silero VAD 把 WAV 切成语音片段，只下载约 1.8 MB 的 VAD 模型
  huiyi-cli listen <wav> [--model <id>] [--language <code>] [--threads <n>]
                      [--official] [--no-download] [--speaker-voices] [--glossary]
      模拟一场会议：VAD 断句 → SenseVoice 识别，打印逐字稿与实时草稿
  huiyi-cli meeting <wav> [--model <id>] [--language <code>] [--threads <n>]
                      [--official] [--no-download] [--translate]
                      [--target <code>] [--engine <id>] [--keep-audio]
                      [--speaker-voices] [--glossary]
      把 WAV 当成一场会议跑完整流程，并写入 session.json
  huiyi-cli import <file> [--model <id>] [--language <code>] [--threads <n>]
                      [--title <text>] [--no-audio] [--no-speaker-voices] [--no-glossary]
      导入音频/视频（mp3、mp4、m4a…），离线识别成一场会议记录
  huiyi-cli export <id> [--format md|txt|srt|srt-source|vtt] [--out <path>]
      导出会议记录；默认写到「下载」文件夹
  huiyi-cli rediarize <id> [--model <id>] [--threads <n>] [--official] [--no-download]
                      [--glossary]
      整场重新分人：重标发言人，并把两个人连着说的句子切开重新识别（要本地录音）
  huiyi-cli translate <text> [--source <code>] [--target <code>] [--engine <id>]
      用免费机器翻译翻译一段文字；engine 为 auto 或 transmart/volcengine/google/yandex/bing
  huiyi-cli say <text> [--voice <name>] [--out <path>]
      用系统 TTS 合成一段语音；--out 写成 WAV，否则只报告时长
  huiyi-cli voices
      列出系统可用的朗读声音
  huiyi-cli interpret <wav> [--model <id>] [--language <code>] [--threads <n>]
                      [--source <code>] [--target <code>] [--engine <id>]
                      [--voice <name>] [--out <path>]
      把一段语音跑完「识别 → 翻译 → 合成译文语音」，验证同传链路

模型 id：sensevoice（默认）、whisper-base、whisper-small
语言：auto（默认）或 zh、en、ja、ko、yue 等
--official：优先官方源，默认优先国内镜像
"
    );
}

#[derive(Clone, Debug)]
struct Options {
    model: AsrModel,
    /// 优先官方源（默认优先国内镜像）。
    official: bool,
    language: String,
    source: String,
    target: String,
    engine: String,
    threads: usize,
    no_download: bool,
    check_only: bool,
    json: bool,
    translate: bool,
    keep_audio: bool,
    no_audio: bool,
    speaker_voices: bool,
    glossary: bool,
    no_speaker_voices: bool,
    no_glossary: bool,
    format: String,
    out: Option<String>,
    title: Option<String>,
    voice: Option<String>,
    positional: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            model: AsrModel::SenseVoice,
            official: false,
            language: "auto".into(),
            source: "auto".into(),
            target: "zh-CN".into(),
            engine: "auto".into(),
            threads: 4,
            no_download: false,
            check_only: false,
            json: false,
            translate: false,
            keep_audio: false,
            no_audio: false,
            speaker_voices: false,
            glossary: false,
            no_speaker_voices: false,
            no_glossary: false,
            format: "md".into(),
            out: None,
            title: None,
            voice: None,
            positional: Vec::new(),
        }
    }
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--model" => {
                let value = iter.next().ok_or("--model 需要一个值")?;
                options.model = AsrModel::parse(value);
            }
            "--language" | "--lang" => {
                options.language = iter.next().ok_or("--language 需要一个值")?.to_string();
            }
            "--target" => {
                options.target = iter.next().ok_or("--target 需要一个值")?.to_string();
            }
            "--source" => {
                options.source = iter.next().ok_or("--source 需要一个值")?.to_string();
            }
            "--engine" => {
                options.engine = iter.next().ok_or("--engine 需要一个值")?.to_string();
            }
            "--threads" => {
                let value = iter.next().ok_or("--threads 需要一个值")?;
                options.threads = value
                    .parse::<usize>()
                    .map_err(|_| format!("线程数不是数字：{value}"))?
                    .max(1);
            }
            "--official" => options.official = true,
            "--mirror" => options.official = false,
            "--no-download" => options.no_download = true,
            "--check" => options.check_only = true,
            "--json" => options.json = true,
            "--translate" => options.translate = true,
            "--keep-audio" => options.keep_audio = true,
            "--no-audio" => options.no_audio = true,
            "--speaker-voices" | "--voices" => options.speaker_voices = true,
            "--glossary" => options.glossary = true,
            "--no-speaker-voices" => options.no_speaker_voices = true,
            "--no-glossary" => options.no_glossary = true,
            "--format" => {
                options.format = iter.next().ok_or("--format 需要一个值")?.to_string();
            }
            "--out" | "--output" => {
                options.out = Some(iter.next().ok_or("--out 需要一个值")?.to_string());
            }
            "--title" => {
                options.title = Some(iter.next().ok_or("--title 需要一个值")?.to_string());
            }
            "--voice" => {
                options.voice = Some(iter.next().ok_or("--voice 需要一个值")?.to_string());
            }
            other if other.starts_with('-') => return Err(format!("不认识的参数：{other}")),
            other => options.positional.push(other.to_string()),
        }
    }
    Ok(options)
}

fn cmd_models(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let store = ModelStore::from_paths();
    println!("模型目录：{}", store.root().display());

    if !options.check_only && !store.is_ready(options.model) {
        let prefer_mirror = !options.official;
        store
            .ensure(options.model, prefer_mirror, &mut progress_printer())
            .map_err(|error| error.to_string())?;
        println!();
    }

    let mut missing = false;
    for file in files_for(options.model) {
        let path = store.path_of(file.relative_path);
        let ready =
            path.is_file() && file.fits(std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0));
        if !ready {
            missing = true;
        }
        println!(
            "{} {:<48} {}",
            if ready { "✓" } else { "·" },
            file.relative_path,
            human_bytes(file.size())
        );
    }
    if missing {
        println!("还有文件缺失；去掉 --check 重新运行即可下载。");
    } else {
        println!("{} 已就绪。", options.model.display_name());
    }
    Ok(())
}

fn cmd_transcribe(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let wav = options
        .positional
        .first()
        .ok_or("需要给出一个 WAV 文件路径")?;
    let path = Path::new(wav);
    if !path.is_file() {
        return Err(format!("找不到文件：{wav}"));
    }

    let store = ModelStore::from_paths();
    ensure_models(&store, &options)?;

    let samples = read_wave_16k(path).map_err(|error| error.to_string())?;
    if samples.is_empty() {
        return Err("WAV 里没有音频".into());
    }
    let audio_seconds = samples.len() as f64 / SAMPLE_RATE as f64;

    let language = options.language.trim();
    let recognizer = Recognizer::create(
        &store,
        options.model,
        options.threads,
        if language.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(language)
        },
    )
    .map_err(|error| error.to_string())?;

    let started = Instant::now();
    let recognized = recognizer.recognize(&samples);
    let elapsed = started.elapsed().as_secs_f64();
    let rtf = if audio_seconds > 0.0 {
        elapsed / audio_seconds
    } else {
        0.0
    };

    if options.json {
        let payload = serde_json::json!({
            "text": recognized.text,
            "lang": recognized.lang,
            "tokens": recognized.tokens,
            "times": recognized.times,
            "model": options.model.id(),
            "audio_seconds": audio_seconds,
            "elapsed_seconds": elapsed,
            "rtf": rtf,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
        return Ok(());
    }

    if recognized.text.is_empty() {
        println!("（没有识别到语音）");
    } else {
        println!("{}", recognized.text);
    }
    eprintln!(
        "语言 {}{}，音频 {:.1} 秒，用时 {:.2} 秒，RTF {:.3}",
        if recognized.lang.is_empty() {
            "未知"
        } else {
            &recognized.lang
        },
        if recognized.tokens.is_empty() {
            String::new()
        } else {
            format!("，{} 个片段", recognized.tokens.len())
        },
        audio_seconds,
        elapsed,
        rtf
    );
    Ok(())
}

/// 模型缺失时按需下载；`--no-download` 时直接报错。
fn ensure_models(store: &ModelStore, options: &Options) -> Result<(), String> {
    if store.is_ready(options.model) {
        return Ok(());
    }
    if options.no_download {
        return Err(format!(
            "{} 的模型尚未下载；去掉 --no-download 或先运行 huiyi-cli models",
            options.model.display_name()
        ));
    }
    eprintln!("正在下载 {} 的模型……", options.model.display_name());
    store
        .ensure(options.model, !options.official, &mut progress_printer())
        .map_err(|error| error.to_string())?;
    eprintln!();
    Ok(())
}

fn cmd_listen(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let wav = options
        .positional
        .first()
        .ok_or("需要给出一个 WAV 文件路径")?;
    let path = Path::new(wav);
    if !path.is_file() {
        return Err(format!("找不到文件：{wav}"));
    }

    let store = ModelStore::from_paths();
    ensure_models(&store, &options)?;

    let samples = read_wave_16k(path).map_err(|error| error.to_string())?;
    if samples.is_empty() {
        return Err("WAV 里没有音频".into());
    }
    let language = options.language.trim();
    let mut engine = ListenEngine::create_with(
        &store,
        options.model,
        options.threads,
        if language.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(language)
        },
        options.speaker_voices,
        options.glossary,
    )
    .map_err(|error| error.to_string())?;

    let started = Instant::now();
    let chunk = SAMPLE_RATE as usize / 10;
    for (index, slice) in samples.chunks(chunk).enumerate() {
        let frame = AudioFrame::new(
            AudioSource::System,
            slice.to_vec(),
            (index * chunk) as f64 / SAMPLE_RATE as f64,
        );
        engine.push(&frame);
    }
    engine.finish();
    let events = engine.drain();
    let elapsed = started.elapsed().as_secs_f64();

    let mut finals = 0;
    let mut partials = 0;
    for event in &events {
        match event {
            ListenEvent::Partial { text, start, .. } => {
                partials += 1;
                println!("草稿 [{start:6.2}s] {text}");
            }
            ListenEvent::Final(line) => {
                finals += 1;
                println!(
                    "[{:6.2}s → {:6.2}s] ({}) {}",
                    line.start, line.end, line.lang, line.text
                );
            }
        }
    }
    eprintln!("{finals} 句逐字稿，{partials} 次实时草稿，用时 {elapsed:.2} 秒");
    Ok(())
}

fn cmd_meeting(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let wav = options
        .positional
        .first()
        .ok_or("需要给出一个 WAV 文件路径")?;
    let path = Path::new(wav);
    if !path.is_file() {
        return Err(format!("找不到文件：{wav}"));
    }

    let store = ModelStore::from_paths();
    ensure_models(&store, &options)?;
    let samples = read_wave_16k(path).map_err(|error| error.to_string())?;
    if samples.is_empty() {
        return Err("WAV 里没有音频".into());
    }
    let language = options.language.trim();
    let listen = ListenEngine::create_with(
        &store,
        options.model,
        options.threads,
        if language.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(language)
        },
        options.speaker_voices,
        options.glossary,
    )
    .map_err(|error| error.to_string())?;
    let sessions =
        SessionStore::open(paths::paths().sessions()).map_err(|error| error.to_string())?;
    let (dst_lang, translator) = if options.translate {
        let target = options.target.trim();
        let target = if target.eq_ignore_ascii_case("auto") {
            "zh-CN"
        } else {
            target
        };
        (
            target.to_string(),
            Some(Translator::new(options.engine.trim(), None)),
        )
    } else {
        ("zh-CN".to_string(), None)
    };
    let mut controller = MeetingController::start(
        sessions,
        listen,
        MeetingOptions {
            dst_lang,
            translator,
            translate: options.translate,
            keep_audio: options.keep_audio,
            mode: MeetingMode::Online,
        },
    )
    .map_err(|error| error.to_string())?;
    let meeting_id = controller.id().to_string();

    let mut lines = 0;
    let mut partials = 0;
    let mut seen = std::collections::HashSet::new();
    let chunk = SAMPLE_RATE as usize / 10;
    for (index, slice) in samples.chunks(chunk).enumerate() {
        let frame = AudioFrame::new(
            AudioSource::System,
            slice.to_vec(),
            (index * chunk) as f64 / SAMPLE_RATE as f64,
        );
        for event in controller.push(&frame) {
            match event {
                MeetingEvent::Line(line) => {
                    if seen.insert(line.id.clone()) {
                        lines += 1;
                        println!(
                            "[{:6.2}s] {} {}",
                            line.t,
                            speaker_label(&line),
                            line.src
                        );
                    }
                    if let Some(dst) = line.dst.as_deref() {
                        println!("         → {dst}");
                    }
                }
                MeetingEvent::Partial { .. } => partials += 1,
                MeetingEvent::State(_) => {}
            }
        }
    }
    let (saved, events) = controller.stop().map_err(|error| error.to_string())?;
    for event in events {
        if let MeetingEvent::Line(line) = event {
            if seen.insert(line.id.clone()) {
                lines += 1;
                println!(
                    "[{:6.2}s] {} {}",
                    line.t,
                    speaker_label(&line),
                    line.src
                );
            }
            if let Some(dst) = line.dst.as_deref() {
                println!("         → {dst}");
            }
        }
    }
    match saved {
        Some(id) => {
            let file = paths::paths().sessions().join(&id).join("session.json");
            println!(
                "已保存会议 {id}：{}\n{lines} 句逐字稿，{partials} 次实时草稿",
                file.display()
            );
        }
        None => println!("没有听到语音，未保存会议（{meeting_id}）"),
    }
    Ok(())
}

fn cmd_import(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let file = options
        .positional
        .first()
        .ok_or("需要给出一个音频或视频文件路径")?;
    let path = Path::new(file);
    if !path.is_file() {
        return Err(format!("找不到文件：{file}"));
    }
    let store = ModelStore::from_paths();
    ensure_models(&store, &options)?;
    let language = options.language.trim();
    let import_options = ImportOptions {
        model: options.model,
        threads: options.threads,
        language: if language.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(language.to_string())
        },
        keep_audio: !options.no_audio,
        title: options.title.clone(),
        speaker_voices: !options.no_speaker_voices,
        glossary: !options.no_glossary,
    };
    let sessions =
        SessionStore::open(paths::paths().sessions()).map_err(|error| error.to_string())?;
    let started = Instant::now();
    let mut last_percent = u64::MAX;
    let mut progress = |value: f64| {
        let percent = (value * 100.0) as u64;
        if percent != last_percent {
            last_percent = percent;
            eprint!("\r识别 {:>3}%", percent);
            let _ = std::io::stderr().flush();
        }
    };
    let session = import::import_with(
        &sessions,
        path,
        &import_options,
        &mut progress,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .map_err(|error| error.to_string())?;
    eprintln!();
    let folder = paths::paths().session_folder(&session.id);
    println!(
        "已导入会议 {}：{}\n{} 句逐字稿，时长 {:.1} 秒，用时 {:.2} 秒{}",
        session.id,
        folder.join("session.json").display(),
        session.lines.len(),
        session.duration_seconds(),
        started.elapsed().as_secs_f64(),
        if session.has_audio {
            "，已保留本地音频"
        } else {
            ""
        }
    );
    Ok(())
}

fn cmd_export(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let id = options
        .positional
        .first()
        .ok_or("需要给出会议 id（Sessions 下的文件夹名）")?;
    let store = SessionStore::open(paths::paths().sessions()).map_err(|error| error.to_string())?;
    let session = store.get(id).ok_or_else(|| {
        format!(
            "找不到会议：{id}（看看 {} 下有哪些）",
            paths::paths().sessions().display()
        )
    })?;
    let format = ExportFormat::parse(&options.format).ok_or_else(|| {
        format!(
            "不认识的格式：{}（md/txt/srt/srt-source/vtt）",
            options.format
        )
    })?;
    let path = match options.out.as_deref() {
        Some(out) => PathBuf::from(out),
        None => default_export_path(session, format),
    };
    export::write(session, format, &path).map_err(|error| error.to_string())?;
    println!("已导出 {}：{}", format.display_name(), path.display());
    Ok(())
}

fn default_export_path(session: &huiyi_core::session::Session, format: ExportFormat) -> PathBuf {
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    dir.join(format!(
        "{}.{}",
        export::safe_file_name(&session.display_title()),
        format.extension()
    ))
}

/// 会后整场重新分人：pyannote 分段 + 声纹聚类重标发言人，两人连着说的句子切开重识别。
fn cmd_rediarize(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let id = options
        .positional
        .first()
        .ok_or("需要给出会议 id（Sessions 下的文件夹名）")?;
    let store = ModelStore::from_paths();
    if !store.is_diarization_ready() {
        if options.no_download {
            return Err("整场分人模型尚未下载；去掉 --no-download 或运行 huiyi-cli models".into());
        }
        eprintln!("正在下载整场分人模型（约 5.7 MB）……");
        store
            .ensure_diarization(!options.official, &mut progress_printer())
            .map_err(|error| error.to_string())?;
        eprintln!();
    }
    let sessions = SessionStore::open(paths::paths().sessions()).map_err(|error| error.to_string())?;
    let mut session = sessions
        .get(id)
        .cloned()
        .ok_or_else(|| format!("找不到会议：{id}"))?;
    let folder = paths::paths().session_folder(id);
    let audio = huiyi_core::record::find_audio(&folder)
        .ok_or_else(|| "这场会议没有本地录音，无法整场重新分人".to_string())?;
    let cache = paths::paths().local.join("cache").join("audio");
    let (samples, rate) =
        huiyi_core::record::audio_pcm(&audio, &cache).map_err(|error| error.to_string())?;
    if rate != SAMPLE_RATE {
        return Err(format!("录音采样率是 {rate} Hz，不是 16 kHz"));
    }
    ensure_models(&store, &options)?;
    let recognizer = Recognizer::create(&store, options.model, options.threads, None)
        .map_err(|error| error.to_string())?;
    let glossary = options.glossary.then(|| {
        huiyi_core::glossary::Glossary::load(&huiyi_core::glossary::file_in(&paths::paths().roaming))
    });
    let started = Instant::now();
    let mut recognize = |pcm: &[f32]| {
        let recognized = recognizer.recognize(pcm);
        (recognized.text, recognized.lang)
    };
    let (lines, report) =
        huiyi_core::rediarize::run(&store, &samples, &session.lines, glossary.as_ref(), &mut recognize)
            .map_err(|error| error.to_string())?;
    session.lines = lines;
    sessions
        .save(&session)
        .map_err(|error| error.to_string())?;
    println!(
        "整场重新分人完成：{} 个声音，改号 {} 句，换人切开 {} 句（{:.1} 秒）",
        report.speakers,
        report.changed,
        report.split,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

fn cmd_translate(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    if options.positional.is_empty() {
        return Err("需要给出要翻译的文字".into());
    }
    let text = options.positional.join(" ");
    let source = options.source.trim();
    let target = options.target.trim();
    let translator = Translator::new(options.engine.trim(), None);
    let started = Instant::now();
    match translator.translate(&text, source, target, Kind::Sentence, None) {
        Some(out) => {
            println!("{out}");
            eprintln!(
                "{source} → {target}，用时 {:.2} 秒",
                started.elapsed().as_secs_f64()
            );
            Ok(())
        }
        None => Err("所有翻译源都没有返回（可能被限流或网络不通）".into()),
    }
}

fn resolve_voice(options: &Options) -> Option<String> {
    match options.voice.clone() {
        Some(name) => Some(name),
        None => {
            let lang = options.language.trim();
            if lang.is_empty() || lang == "auto" {
                None
            } else {
                tts::pick_voice(&tts::voices(), lang).map(|found| found.name.clone())
            }
        }
    }
}

fn cmd_say(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let text = options.positional.join(" ");
    if text.trim().is_empty() {
        return Err("需要给出要朗读的文字".into());
    }
    let voice = resolve_voice(&options);
    let (samples, rate) = tts::synth_to_pcm(&text, voice.as_deref())?;
    let seconds = samples.len() as f64 / rate as f64;
    match options.out.as_deref() {
        Some(path) => {
            let path = Path::new(path);
            let mut writer = WavWriter::create(path).map_err(|error| error.to_string())?;
            writer.write(&samples).map_err(|error| error.to_string())?;
            writer.finish().map_err(|error| error.to_string())?;
            println!("已合成 {seconds:.2} 秒，写到 {}", path.display());
        }
        None => {
            println!(
                "已合成 {seconds:.2} 秒，{} 个采样（{rate} Hz）",
                samples.len()
            );
        }
    }
    Ok(())
}

fn cmd_voices() -> Result<(), String> {
    let voices = tts::voices();
    if voices.is_empty() {
        println!("没有读到系统朗读声音（可能不支持 say）。");
        return Ok(());
    }
    for voice in voices {
        println!("{:<24} {}", voice.lang, voice.name);
    }
    Ok(())
}

/// 把要朗读的译文合成成 PCM 攒起来，交给 CLI 写文件或报告时长。
struct SynthSpeaker {
    voice: Option<String>,
    played: Mutex<Option<(Vec<f32>, u32)>>,
}

impl Speaker for SynthSpeaker {
    fn speak(&self, text: &str) -> Result<(), String> {
        let pcm = tts::synth_to_pcm(text, self.voice.as_deref())?;
        *self.played.lock().unwrap() = Some(pcm);
        Ok(())
    }
}

fn cmd_interpret(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let wav = options
        .positional
        .first()
        .ok_or("需要给出一个 WAV 文件路径")?;
    let path = Path::new(wav);
    if !path.is_file() {
        return Err(format!("找不到文件：{wav}"));
    }

    let store = ModelStore::from_paths();
    ensure_models(&store, &options)?;
    let recognizer = Recognizer::create(
        &store,
        options.model,
        options.threads,
        Some(options.language.as_str()),
    )
    .map_err(|error| error.to_string())?;
    let samples = read_wave_16k(path).map_err(|error| error.to_string())?;

    let translator = Translator::new(options.engine.trim(), None);
    let source = options.source.trim().to_string();
    let target = options.target.trim().to_string();
    let speaker = SynthSpeaker {
        voice: resolve_voice(&options),
        played: Mutex::new(None),
    };

    let started = Instant::now();
    let outcome = interpret::interpret_segment(
        &samples,
        false,
        |buffer| Some(recognizer.recognize(buffer).text),
        |text| translator.translate(text, &source, &target, Kind::Sentence, None),
        &speaker,
    )?;
    let Some(outcome) = outcome else {
        println!("没有识别到可翻译的内容（{} ms）", started.elapsed().as_millis());
        return Ok(());
    };
    println!("原文：{}", outcome.source);
    match outcome.translation.as_deref() {
        Some(text) => println!("译文：{text}"),
        None => println!("译文：（翻译失败，未朗读）"),
    }
    if !outcome.spoke {
        return Ok(());
    }

    let Some((pcm, rate)) = speaker.played.lock().unwrap().take() else {
        return Ok(());
    };
    let seconds = pcm.len() as f64 / rate as f64;
    match options.out.as_deref() {
        Some(out) => {
            let out = Path::new(out);
            let mut writer = WavWriter::create(out).map_err(|error| error.to_string())?;
            writer.write(&pcm).map_err(|error| error.to_string())?;
            writer.finish().map_err(|error| error.to_string())?;
            println!("已合成 {seconds:.2} 秒译文语音，写到 {}", out.display());
        }
        None => println!("已合成 {seconds:.2} 秒译文语音"),
    }
    Ok(())
}

fn cmd_vad(args: &[String]) -> Result<(), String> {
    let options = parse_options(args)?;
    let wav = options
        .positional
        .first()
        .ok_or("需要给出一个 WAV 文件路径")?;
    let path = Path::new(wav);
    if !path.is_file() {
        return Err(format!("找不到文件：{wav}"));
    }

    let store = ModelStore::from_paths();
    if !store.is_vad_ready() {
        if options.no_download {
            return Err("VAD 模型尚未下载；去掉 --no-download 或先运行 huiyi-cli models".into());
        }
        eprintln!("正在下载 VAD 模型……");
        store
            .ensure_vad(!options.official, &mut progress_printer())
            .map_err(|error| error.to_string())?;
        eprintln!();
    }

    let samples = read_wave_16k(path).map_err(|error| error.to_string())?;
    if samples.is_empty() {
        return Err("WAV 里没有音频".into());
    }
    let audio_seconds = samples.len() as f64 / SAMPLE_RATE as f64;

    let started = Instant::now();
    let mut listener = ChannelListener::create(&store, AudioSource::System, VadOptions::default())
        .map_err(|error| error.to_string())?;
    let mut segments: Vec<SpeechSegment> = Vec::new();
    // 按 100 ms 一块送入，模拟实时收集。
    for chunk in samples.chunks(SAMPLE_RATE as usize / 10) {
        segments.extend(listener.push(chunk));
    }
    segments.extend(listener.flush());
    segments.retain(|segment| !segment.samples.is_empty());
    let elapsed = started.elapsed().as_secs_f64();

    if options.json {
        let payload = serde_json::json!({
            "audio_seconds": audio_seconds,
            "elapsed_seconds": elapsed,
            "segments": segments.iter().map(|segment| serde_json::json!({
                "start": segment.start,
                "end": segment.end,
                "seconds": segment.seconds(),
                "samples": segment.samples.len(),
            })).collect::<Vec<_>>(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
        return Ok(());
    }

    for (index, segment) in segments.iter().enumerate() {
        println!(
            "{:>2}. {:6.2}s → {:6.2}s  {:5.2} 秒  {} 样本",
            index + 1,
            segment.start,
            segment.end,
            segment.seconds(),
            segment.samples.len()
        );
    }
    let speech_seconds: f64 = segments.iter().map(SpeechSegment::seconds).sum();
    println!(
        "共 {} 段语音，语音 {:.1} 秒 / 音频 {:.1} 秒，用时 {:.2} 秒",
        segments.len(),
        speech_seconds,
        audio_seconds,
        elapsed
    );
    Ok(())
}

/// 打印用：`them#0` 表示电脑声音里分出来的第 0 个声音。
fn speaker_label(line: &TranscriptLine) -> String {
    match line.voice {
        Some(voice) => format!("{}#{}", line.speaker, voice),
        None => line.speaker.clone(),
    }
}

/// 下载进度：同一行刷新百分比，结束后由调用方换行。
fn progress_printer() -> impl FnMut(u64, u64) {
    let mut last_percent = u64::MAX;
    move |done: u64, total: u64| {
        let percent = if total == 0 { 100 } else { done * 100 / total };
        if percent != last_percent {
            last_percent = percent;
            print!(
                "\r下载 {percent:>3}%  {} / {}",
                human_bytes(done),
                human_bytes(total)
            );
            let _ = std::io::stdout().flush();
        }
    }
}

fn human_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}
