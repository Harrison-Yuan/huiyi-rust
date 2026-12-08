use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum MicEvent {
    /// 0–1 的瞬时电平，界面用来画电平条。
    Level(f32),
    Error(String),
}

type Handler = Arc<Mutex<dyn FnMut(MicEvent) + Send>>;

/// 默认输入设备的电平监听。音频线程自己持有 cpal stream，不跨线程移动。
pub struct MicMonitor {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl MicMonitor {
    pub fn start<F>(on_event: F) -> Result<Self, String>
    where
        F: FnMut(MicEvent) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handler: Handler = Arc::new(Mutex::new(on_event));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let join = thread::Builder::new()
            .name("huiyi-mic".into())
            .spawn(move || {
                if let Err(error) = run(thread_stop, handler.clone(), ready_tx.clone()) {
                    let _ = ready_tx.send(Err(error));
                }
            })
            .map_err(|error| format!("无法启动麦克风线程：{error}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(Self {
                stop,
                join: Some(join),
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err("麦克风启动超时".into()),
        }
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

fn run(stop: Arc<AtomicBool>, handler: Handler, ready: mpsc::SyncSender<Result<(), String>>) -> Result<(), String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "没有可用的麦克风".to_string())?;
    let supported = device
        .default_input_config()
        .map_err(|error| format!("无法读取麦克风格式：{error}"))?;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(&device, &config, handler)?,
        SampleFormat::I16 => build::<i16>(&device, &config, handler)?,
        SampleFormat::U16 => build::<u16>(&device, &config, handler)?,
        other => return Err(format!("暂不支持的麦克风采样格式：{other:?}")),
    };
    stream
        .play()
        .map_err(|error| format!("麦克风开始失败：{error}"))?;
    let _ = ready.send(Ok(()));

    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    handler: Handler,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let data_handler = Arc::clone(&handler);
    let error_handler = Arc::clone(&handler);
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                if data.is_empty() {
                    return;
                }
                let mut sum = 0.0f32;
                for &sample in data {
                    let value = f32::from_sample(sample);
                    sum += value * value;
                }
                let rms = (sum / data.len() as f32).sqrt();
                // 语音的 RMS 通常很小，乘 8 让界面上的电平条更容易看懂。
                let level = (rms * 8.0).clamp(0.0, 1.0);
                if let Ok(mut handler) = data_handler.lock() {
                    handler(MicEvent::Level(level));
                }
            },
            move |error| {
                if let Ok(mut handler) = error_handler.lock() {
                    handler(MicEvent::Error(format!("麦克风错误：{error}")));
                }
            },
            None,
        )
        .map_err(|error| format!("无法打开麦克风：{error}"))
}
