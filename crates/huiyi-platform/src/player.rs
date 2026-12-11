//! 本机音频播放：点逐字稿某一句，从录音的对应位置开始播。
//!
//! cpal 的输出流不是 `Send`，所以设备与流都留在播放线程里，外部只发命令、读进度。
//! 参考实现：`huiyi/src/HuiYi.Platform.Windows/WindowsAudioArchive.cs` 里的本地播放器。

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use huiyi_core::audio::Resampler;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

enum Command {
    Play {
        samples: Vec<f32>,
        rate: u32,
        start: f64,
        reply: SyncSender<Result<(), String>>,
    },
    Pause,
    Resume,
    Stop,
    Shutdown,
}

/// 一个 16 kHz 单声道录音的播放器；同一时间只播一段。
pub struct Player {
    sender: Sender<Command>,
    join: Option<JoinHandle<()>>,
    position_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
}

impl Player {
    /// 打开默认输出设备；没有设备时返回错误，界面提示即可。
    pub fn open() -> Result<Self, String> {
        Self::open_named(None)
    }

    /// 打开指定名字的输出设备（例如 BlackHole）；找不到时退回默认设备。
    pub fn open_named(name: Option<&str>) -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let position_ms = Arc::new(AtomicU64::new(0));
        let duration_ms = Arc::new(AtomicU64::new(0));
        let playing = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let device_name = name.map(str::to_string);

        let thread_position = Arc::clone(&position_ms);
        let thread_duration = Arc::clone(&duration_ms);
        let thread_playing = Arc::clone(&playing);
        let thread_paused = Arc::clone(&paused);
        let join = thread::Builder::new()
            .name("huiyi-player".into())
            .spawn(move || {
                run(
                    receiver,
                    thread_position,
                    thread_duration,
                    thread_playing,
                    thread_paused,
                    ready_tx,
                    device_name,
                )
            })
            .map_err(|error| format!("无法启动播放线程：{error}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(Self {
                sender,
                join: Some(join),
                position_ms,
                duration_ms,
                playing,
                paused,
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err("播放设备启动超时".into()),
        }
    }

    /// 从头（或 `start_seconds`）播放一段 16 kHz 单声道样本；会先停掉上一段。
    pub fn play(&self, samples: Vec<f32>, rate: u32, start_seconds: f64) -> Result<(), String> {
        if samples.is_empty() {
            return Err("没有可播放的音频".into());
        }
        let (reply, reply_rx) = mpsc::sync_channel(1);
        self.sender
            .send(Command::Play {
                samples,
                rate,
                start: start_seconds.max(0.0),
                reply,
            })
            .map_err(|_| "播放线程已退出".to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "播放启动超时".to_string())?
    }

    pub fn pause(&self) {
        let _ = self.sender.send(Command::Pause);
    }

    pub fn resume(&self) {
        let _ = self.sender.send(Command::Resume);
    }

    pub fn stop(&self) {
        let _ = self.sender.send(Command::Stop);
    }

    pub fn position_seconds(&self) -> f64 {
        self.position_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    /// 当前这段音频的总时长（秒）；没在播时为 0。
    pub fn duration_seconds(&self) -> f64 {
        self.duration_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    /// 是不是暂停在中途（区别于播完或没播）。
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.sender.send(Command::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn device_matches(device: &cpal::Device, want: &str) -> bool {
    let Ok(name) = device.name() else {
        return false;
    };
    name == want || name.to_ascii_lowercase().contains(&want.to_ascii_lowercase())
}

fn run(
    receiver: Receiver<Command>,
    position_ms: Arc<AtomicU64>,
    duration_ms: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    ready: SyncSender<Result<(), String>>,
    device_name: Option<String>,
) {
    let host = cpal::default_host();
    let device = match device_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => host
            .output_devices()
            .ok()
            .and_then(|iter| iter.into_iter().find(|device| device_matches(device, name)))
            .or_else(|| host.default_output_device()),
        None => host.default_output_device(),
    };
    let Some(device) = device else {
        let _ = ready.send(Err("没有可用的音频输出设备".into()));
        return;
    };
    let supported = match device.default_output_config() {
        Ok(supported) => supported,
        Err(error) => {
            let _ = ready.send(Err(format!("无法读取音频输出格式：{error}")));
            return;
        }
    };
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let device_rate = config.sample_rate.0;
    let _ = ready.send(Ok(()));

    let mut stream: Option<cpal::Stream> = None;
    while let Ok(command) = receiver.recv() {
        match command {
            Command::Play {
                samples,
                rate,
                start,
                reply,
            } => {
                playing.store(false, Ordering::Relaxed);
                paused.store(false, Ordering::Relaxed);
                // 先放掉上一段，避免两个输出流同时占着设备。
                drop(stream.take());
                let data = if rate == device_rate {
                    samples
                } else {
                    Resampler::new(rate, device_rate).process(&samples)
                };
                let offset = ((start * device_rate as f64) as usize).min(data.len());
                duration_ms.store(
                    (data.len() as f64 * 1000.0 / device_rate as f64) as u64,
                    Ordering::Relaxed,
                );
                let cursor = Arc::new(AtomicUsize::new(offset));
                position_ms.store(
                    (offset as f64 * 1000.0 / device_rate as f64) as u64,
                    Ordering::Relaxed,
                );
                let data = Arc::new(data);
                let result = match sample_format {
                    SampleFormat::F32 => build::<f32>(
                        &device,
                        &config,
                        Arc::clone(&data),
                        Arc::clone(&cursor),
                        Arc::clone(&position_ms),
                        Arc::clone(&playing),
                        device_rate,
                    ),
                    SampleFormat::I16 => build::<i16>(
                        &device,
                        &config,
                        Arc::clone(&data),
                        Arc::clone(&cursor),
                        Arc::clone(&position_ms),
                        Arc::clone(&playing),
                        device_rate,
                    ),
                    SampleFormat::U16 => build::<u16>(
                        &device,
                        &config,
                        Arc::clone(&data),
                        Arc::clone(&cursor),
                        Arc::clone(&position_ms),
                        Arc::clone(&playing),
                        device_rate,
                    ),
                    other => Err(format!("暂不支持的音频输出格式：{other:?}")),
                }
                .and_then(|stream| {
                    stream
                        .play()
                        .map_err(|error| format!("音频输出开始失败：{error}"))?;
                    Ok(stream)
                });
                match result {
                    Ok(next) => {
                        playing.store(true, Ordering::Relaxed);
                        stream = Some(next);
                        let _ = reply.send(Ok(()));
                    }
                    Err(error) => {
                        let _ = reply.send(Err(error));
                    }
                }
            }
            Command::Pause => {
                if stream.is_some() {
                    playing.store(false, Ordering::Relaxed);
                    paused.store(true, Ordering::Relaxed);
                }
            }
            Command::Resume => {
                if stream.is_some() {
                    playing.store(true, Ordering::Relaxed);
                    paused.store(false, Ordering::Relaxed);
                }
            }
            Command::Stop => {
                playing.store(false, Ordering::Relaxed);
                paused.store(false, Ordering::Relaxed);
                drop(stream.take());
                position_ms.store(0, Ordering::Relaxed);
                duration_ms.store(0, Ordering::Relaxed);
            }
            Command::Shutdown => {
                playing.store(false, Ordering::Relaxed);
                paused.store(false, Ordering::Relaxed);
                drop(stream.take());
                break;
            }
        }
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    data: Arc<Vec<f32>>,
    cursor: Arc<AtomicUsize>,
    position_ms: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    rate: u32,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let channels = (config.channels as usize).max(1);
    let length = data.len();
    device
        .build_output_stream(
            config,
            move |output: &mut [T], _| {
                let active = playing.load(Ordering::Relaxed);
                let mut at = cursor.load(Ordering::Relaxed);
                for frame in output.chunks_mut(channels) {
                    let value = if active && at < length {
                        let value = data[at];
                        at += 1;
                        value
                    } else {
                        0.0
                    };
                    let sample = T::from_sample(value);
                    for slot in frame.iter_mut() {
                        *slot = sample;
                    }
                }
                if active {
                    cursor.store(at, Ordering::Relaxed);
                    position_ms.store((at as f64 * 1000.0 / rate as f64) as u64, Ordering::Relaxed);
                    if at >= length {
                        playing.store(false, Ordering::Relaxed);
                    }
                }
            },
            move |error| eprintln!("player: {error}"),
            None,
        )
        .map_err(|error| format!("无法打开音频输出：{error}"))
}
