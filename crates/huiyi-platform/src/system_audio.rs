use huiyi_core::asr::SAMPLE_RATE;
use huiyi_core::audio::{AudioFrame, AudioSource, Resampler};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

type Callback = Arc<Mutex<Box<dyn FnMut(SystemAudioEvent) + Send>>>;

#[derive(Debug, Clone)]
pub enum SystemAudioEvent {
    /// 16 kHz 单声道样本、电平与起点时间。
    Frame(AudioFrame),
    Error(String),
}

/// 电脑正在播放的声音。macOS 上用 ScreenCaptureKit，首次使用需要“屏幕与系统录音”权限。
pub struct SystemAudioMonitor {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl SystemAudioMonitor {
    pub fn start<F>(on_event: F) -> Result<Self, String>
    where
        F: FnMut(SystemAudioEvent) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let callback: Callback = Arc::new(Mutex::new(Box::new(on_event)));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let join = thread::Builder::new()
            .name("huiyi-system-audio".into())
            .spawn(move || {
                if let Err(error) = run(thread_stop, callback.clone(), ready_tx.clone()) {
                    let _ = ready_tx.send(Err(error));
                }
            })
            .map_err(|error| format!("无法启动系统声音线程：{error}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(8)) {
            Ok(Ok(())) => Ok(Self {
                stop,
                join: Some(join),
            }),
            Ok(Err(error)) => Err(error),
            Err(_) => Err("系统声音启动超时（如果弹出了权限请求，请允许后重试）".into()),
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for SystemAudioMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use screencapturekit::prelude::*;
    use screencapturekit::AudioBuffer;

    struct CaptureState {
        resampler: Resampler,
        callback: Callback,
        /// 已输出的 16 kHz 样本数，用来算帧的起点时间。
        consumed: u64,
    }

    pub fn run(
        stop: Arc<AtomicBool>,
        callback: Callback,
        ready: mpsc::SyncSender<Result<(), String>>,
    ) -> Result<(), String> {
        let content = SCShareableContent::get().map_err(|error| {
            format!("无法读取屏幕内容：{error}（请在系统设置 › 隐私与安全性 › 屏幕与系统录音中允许会译）")
        })?;
        let displays = content.displays();
        let display = displays
            .first()
            .ok_or_else(|| "没有可用的显示器".to_string())?;
        let filter = SCContentFilter::create()
            .with_display(display)
            .with_excluding_windows(&[])
            .build()
            .map_err(|error| format!("无法创建系统声音过滤器：{error}"))?;
        let config = SCStreamConfiguration::new()
            .with_captures_audio(true)
            .with_sample_rate(48_000)
            .with_channel_count(2)
            .with_excludes_current_process_audio(true);
        let mut stream =
            SCStream::new(&filter, &config).map_err(|error| format!("无法创建系统声音流：{error}"))?;

        let state = Arc::new(Mutex::new(CaptureState {
            resampler: Resampler::new(48_000, SAMPLE_RATE),
            callback,
            consumed: 0,
        }));
        let handler_state = Arc::clone(&state);
        stream
            .add_output_handler(
                move |sample: CMSampleBuffer, kind: SCStreamOutputType| {
                    if !matches!(kind, SCStreamOutputType::Audio) {
                        return;
                    }
                    let mono = downmix_audio(&sample);
                    if mono.is_empty() {
                        return;
                    }
                    let Ok(mut state) = handler_state.lock() else {
                        return;
                    };
                    let samples = state.resampler.process(&mono);
                    if samples.is_empty() {
                        return;
                    }
                    let t = state.consumed as f64 / SAMPLE_RATE as f64;
                    state.consumed += samples.len() as u64;
                    let frame = AudioFrame::new(AudioSource::System, samples, t);
                    let mut callback = state.callback.lock().unwrap_or_else(|error| error.into_inner());
                    (*callback)(SystemAudioEvent::Frame(frame));
                },
                SCStreamOutputType::Audio,
            )
            .map_err(|error| format!("无法注册系统声音回调：{error}"))?;
        stream
            .start_capture()
            .map_err(|error| format!("系统声音开始失败：{error}"))?;
        let _ = ready.send(Ok(()));

        while !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(100));
        }
        let _ = stream.stop_capture();
        Ok(())
    }

    /// ScreenCaptureKit 输出的是 AudioBufferList：可能是单缓冲多声道（交错），也可能是每声道一个缓冲。
    fn downmix_audio(sample: &CMSampleBuffer) -> Vec<f32> {
        let Ok(list) = sample.audio_buffer_list() else {
            return Vec::new();
        };
        let count = list.num_buffers();
        if count == 0 {
            return Vec::new();
        }
        let mut channels: Vec<Vec<f32>> = Vec::new();
        for index in 0..count {
            if let Some(buffer) = list.get(index) {
                channels.push(buffer_to_mono(buffer));
            }
        }
        if channels.is_empty() {
            return Vec::new();
        }
        let frames = channels.iter().map(Vec::len).min().unwrap_or(0);
        let mut output = vec![0.0f32; frames];
        for channel in &channels {
            for (index, value) in channel.iter().take(frames).enumerate() {
                output[index] += *value;
            }
        }
        let divisor = channels.len() as f32;
        for value in &mut output {
            *value /= divisor;
        }
        output
    }

    fn buffer_to_mono(buffer: &AudioBuffer) -> Vec<f32> {
        let bytes = buffer.data();
        let channels = (buffer.number_channels as usize).max(1);
        if bytes.len() % (4 * channels) != 0 && bytes.len() % (2 * channels) == 0 {
            return bytes_to_mono_i16(bytes, channels);
        }
        let frames = bytes.len() / (4 * channels);
        let mut output = Vec::with_capacity(frames);
        for frame in 0..frames {
            let mut sum = 0.0f32;
            for channel in 0..channels {
                sum += sample_f32(bytes, frame * channels + channel);
            }
            output.push(sum / channels as f32);
        }
        output
    }

    fn sample_f32(bytes: &[u8], index: usize) -> f32 {
        let offset = index * 4;
        if offset + 4 > bytes.len() {
            return 0.0;
        }
        f32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    }

    fn bytes_to_mono_i16(bytes: &[u8], channels: usize) -> Vec<f32> {
        let frames = bytes.len() / (2 * channels);
        let mut output = Vec::with_capacity(frames);
        for frame in 0..frames {
            let mut sum = 0.0f32;
            for channel in 0..channels {
                let offset = (frame * channels + channel) * 2;
                if offset + 2 <= bytes.len() {
                    let value = i16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
                    sum += value as f32 / 32768.0;
                }
            }
            output.push(sum / channels as f32);
        }
        output
    }
}

#[cfg(target_os = "macos")]
use macos::run;

#[cfg(not(target_os = "macos"))]
fn run(
    _stop: Arc<AtomicBool>,
    _callback: Callback,
    ready: mpsc::SyncSender<Result<(), String>>,
) -> Result<(), String> {
    let _ = ready.send(Err("系统声音采集目前只实现了 macOS".into()));
    Ok(())
}
