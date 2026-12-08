//! 会译命令行：不打开界面就能下载模型、对 WAV 做离线识别。
//!
//! 用法见 `huiyi-cli --help`。

use huiyi_core::asr::{read_wave_16k, Recognizer, SAMPLE_RATE};
use huiyi_core::audio::AudioSource;
use huiyi_core::listen::{ChannelListener, SpeechSegment};
use huiyi_core::models::{files_for, AsrModel, ModelStore};
use huiyi_core::vad::VadOptions;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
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
    threads: usize,
    no_download: bool,
    check_only: bool,
    json: bool,
    positional: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            model: AsrModel::SenseVoice,
            official: false,
            language: "auto".into(),
            threads: 4,
            no_download: false,
            check_only: false,
            json: false,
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
    if !store.is_ready(options.model) {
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
    }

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
