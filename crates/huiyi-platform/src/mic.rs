use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use huiyi_core::asr::SAMPLE_RATE;
use huiyi_core::audio::{AudioFrame, AudioSource, Resampler};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum MicEvent {
    /// 16 kHz 单声道样本、电平与起点时间。
    Frame(AudioFrame),
    Error(String),
}

type Handler = Arc<Mutex<dyn FnMut(MicEvent) + Send>>;

/// 默认输入设备的监听：输出 16 kHz 单声道帧。
pub struct MicMonitor {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    /// 实际打开的设备名；设备被拔掉或默认输入变了，值班线程据此重开。
    device_name: String,
    /// cpal 报过错（拔设备时常见）；置位后由值班线程重开。
    errored: Arc<AtomicBool>,
}

impl MicMonitor {
    pub fn start<F>(on_event: F) -> Result<Self, String>
    where
        F: FnMut(MicEvent) + Send + 'static,
    {
        Self::start_named(None, on_event)
    }

    /// 打开指定名字的输入设备（例如同传时默认输入已切到 BlackHole，
    /// 仍要按名字打开物理麦克风）；找不到时退回默认输入。
    pub fn start_named<F>(name: Option<&str>, on_event: F) -> Result<Self, String>
    where
        F: FnMut(MicEvent) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let errored = Arc::new(AtomicBool::new(false));
        let thread_errored = Arc::clone(&errored);
        let handler: Handler = Arc::new(Mutex::new(on_event));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<String, String>>(1);
        let device_name = name.map(str::to_string);

        let join = thread::Builder::new()
            .name("huiyi-mic".into())
            .spawn(move || {
                if let Err(error) = run(
                    thread_stop,
                    handler.clone(),
                    ready_tx.clone(),
                    device_name,
                    thread_errored,
                ) {
                    let _ = ready_tx.send(Err(error));
                }
            })
            .map_err(|error| format!("无法启动麦克风线程：{error}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(opened)) => Ok(Self {
                stop,
                join: Some(join),
                device_name: opened,
                errored,
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err("麦克风启动超时".into()),
        }
    }

    /// 实际打开的设备名。
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// 流报过错，需要重开。
    pub fn needs_restart(&self) -> bool {
        self.errored.load(Ordering::Relaxed)
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for MicMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    stop: Arc<AtomicBool>,
    handler: Handler,
    ready: mpsc::SyncSender<Result<String, String>>,
    device_name: Option<String>,
    errored: Arc<AtomicBool>,
) -> Result<(), String> {
    let host = cpal::default_host();
    let device = device_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .and_then(|name| {
            host.input_devices().ok().and_then(|devices| {
                devices
                    .into_iter()
                    .find(|device| device_matches(device, name))
            })
        })
        .or_else(|| host.default_input_device())
        .ok_or_else(|| "没有可用的麦克风".to_string())?;
    let opened = device.name().unwrap_or_else(|_| "默认麦克风".into());
    let supported = device
        .default_input_config()
        .map_err(|error| format!("无法读取麦克风格式：{error}"))?;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(&device, &config, handler, Arc::clone(&errored))?,
        SampleFormat::I16 => build::<i16>(&device, &config, handler, Arc::clone(&errored))?,
        SampleFormat::U16 => build::<u16>(&device, &config, handler, Arc::clone(&errored))?,
        other => return Err(format!("暂不支持的麦克风采样格式：{other:?}")),
    };
    stream
        .play()
        .map_err(|error| format!("麦克风开始失败：{error}"))?;
    let _ = ready.send(Ok(opened));

    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn device_matches(device: &cpal::Device, want: &str) -> bool {
    let Ok(name) = device.name() else {
        return false;
    };
    name == want || name.to_ascii_lowercase().contains(&want.to_ascii_lowercase())
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    handler: Handler,
    errored: Arc<AtomicBool>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = (config.channels as usize).max(1);
    let mut resampler = Resampler::new(config.sample_rate.0, SAMPLE_RATE);
    let mut consumed: u64 = 0;
    let data_handler = Arc::clone(&handler);
    let error_handler = Arc::clone(&handler);
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                if data.is_empty() {
                    return;
                }
                // 多声道先平均成单声道，再统一降到 16 kHz。
                let mono: Vec<f32> = data
                    .chunks(channels)
                    .map(|frame| {
                        let sum: f32 = frame.iter().map(|&sample| f32::from_sample(sample)).sum();
                        sum / frame.len() as f32
                    })
                    .collect();
                let samples = resampler.process(&mono);
                if samples.is_empty() {
                    return;
                }
                let t = consumed as f64 / SAMPLE_RATE as f64;
                consumed += samples.len() as u64;
                let frame = AudioFrame::new(AudioSource::Mic, samples, t);
                if let Ok(mut handler) = data_handler.lock() {
                    handler(MicEvent::Frame(frame));
                }
            },
            move |error| {
                errored.store(true, Ordering::Relaxed);
                if let Ok(mut handler) = error_handler.lock() {
                    handler(MicEvent::Error(format!("麦克风错误：{error}")));
                }
            },
            None,
        )
        .map_err(|error| format!("无法打开麦克风：{error}"))
}
