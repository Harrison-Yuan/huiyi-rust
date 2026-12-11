//! 音频基础：统一帧、电平、多相 FIR 重采样。
//!
//! 所有采集源最终都输出 16 kHz 单声道 `AudioFrame`；识别与 VAD 只认这种帧。

/// 音频来自哪一路。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioSource {
    /// 麦克风：自己说的话、会议室里围着麦克风的人。
    Mic,
    /// 电脑正在播放的声音：会议软件、直播、视频。
    System,
}

impl AudioSource {
    pub fn id(self) -> &'static str {
        match self {
            AudioSource::Mic => "mic",
            AudioSource::System => "system",
        }
    }
}

/// 一路采集源的统一输出：16 kHz 单声道样本、电平与起点时间。
#[derive(Clone, Debug)]
pub struct AudioFrame {
    pub source: AudioSource,
    /// 16 kHz 单声道 f32 样本。
    pub samples: Vec<f32>,
    /// 0–1 的瞬时电平。
    pub level: f32,
    /// 这一块第一个样本从开始收听算起的秒数。
    pub t: f64,
}

impl AudioFrame {
    pub fn new(source: AudioSource, samples: Vec<f32>, t: f64) -> Self {
        let level = level(&samples);
        Self {
            source,
            samples,
            level,
            t,
        }
    }
}

/// 16 kHz 单声道块的电平（0–1），界面用；不做任何压缩或归一化。
pub fn level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|value| value * value).sum();
    let rms = (sum / samples.len() as f32).sqrt();
    (rms * 8.0).clamp(0.0, 1.0)
}

/// 多相 FIR 重采样，支持任意输入/输出采样率。
///
/// 系数是加窗 sinc 低通，按有理数比例 L/M 分相；输出位置用整数精确计算，
/// 因此同一段音频无论一次送入还是分块送入，输出完全一致，跨块也没有接缝。
pub struct Resampler {
    input_rate: u32,
    output_rate: u32,
    /// 上采样倍数 L（约分后）。
    up: u64,
    /// 下采样倍数 M（约分后）。
    down: u64,
    /// 每一相的抽头数。
    taps: usize,
    /// `phases[p]` 对应输出位置的小数部分 p/L。
    phases: Vec<Vec<f32>>,
    /// 最近输入样本；`buffer[0]` 的绝对序号是 `buffer_start`（可能为负，前面补零）。
    buffer: Vec<f32>,
    buffer_start: i64,
    /// 已产生的输出样本数。
    out_count: u64,
}

impl Resampler {
    pub fn new(input_rate: u32, output_rate: u32) -> Self {
        assert!(input_rate > 0 && output_rate > 0, "采样率必须大于 0");
        let divisor = gcd(input_rate as u64, output_rate as u64);
        let up = output_rate as u64 / divisor;
        let down = input_rate as u64 / divisor;
        let taps = 24;
        let phases = build_phases(input_rate, output_rate, up, taps);
        Self {
            input_rate,
            output_rate,
            up,
            down,
            taps,
            phases,
            buffer: vec![0.0; taps - 1],
            buffer_start: -(taps as i64 - 1),
            out_count: 0,
        }
    }

    pub fn input_rate(&self) -> u32 {
        self.input_rate
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }

    /// 连续送入任意长度的块，返回这一块能产生的输出；内部保留跨块历史。
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if self.input_rate == self.output_rate {
            return input.to_vec();
        }
        self.buffer.extend_from_slice(input);
        let mut output =
            Vec::with_capacity((input.len() as u64 * self.up / self.down) as usize + 1);
        loop {
            let position = self.out_count * self.down;
            let index = (position / self.up) as i64;
            let phase = (position % self.up) as usize;
            let offset = index - self.buffer_start;
            if offset < 0 {
                // 理论上不会发生；跳过这一拍，避免死循环。
                self.out_count += 1;
                continue;
            }
            if offset as usize >= self.buffer.len() {
                break;
            }
            let mut sum = 0.0f32;
            for (tap, coefficient) in self.phases[phase].iter().enumerate() {
                let sample = offset - tap as i64;
                if sample < 0 {
                    break;
                }
                sum += coefficient * self.buffer[sample as usize];
            }
            output.push(sum);
            self.out_count += 1;
        }
        // 只保留下一拍还需要的抽头数，避免缓冲无限增长。
        let next_index = (self.out_count * self.down / self.up) as i64;
        let keep_from = next_index - self.taps as i64 + 1;
        if keep_from > self.buffer_start {
            let drop = ((keep_from - self.buffer_start) as usize).min(self.buffer.len());
            self.buffer.drain(..drop);
            self.buffer_start += drop as i64;
        }
        output
    }

    /// 丢掉内部历史，例如重新打开设备后。
    pub fn reset(&mut self) {
        self.buffer = vec![0.0; self.taps - 1];
        self.buffer_start = -(self.taps as i64 - 1);
        self.out_count = 0;
    }
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a.max(1)
}

/// 加窗 sinc 低通，按相位采样后每一相归一化，保证直流增益为 1。
fn build_phases(input_rate: u32, output_rate: u32, up: u64, taps: usize) -> Vec<Vec<f32>> {
    let ratio = output_rate as f64 / input_rate as f64;
    // 相对输入采样率的截止频率；留 5% 过渡带，避免降采样时混叠。
    let cutoff = 0.5 * ratio.min(1.0) * 0.95;
    let up = up as usize;
    let center = (taps as f64 - 1.0) / 2.0;
    let mut phases = Vec::with_capacity(up);
    for phase in 0..up {
        let fraction = phase as f64 / up as f64;
        let mut coefficients = vec![0.0f32; taps];
        let mut sum = 0.0f64;
        for (tap, coefficient) in coefficients.iter_mut().enumerate() {
            let t = tap as f64 + fraction - center;
            let x = 2.0 * std::f64::consts::PI * cutoff * t;
            let sinc = if t.abs() < 1e-9 { 1.0 } else { x.sin() / x };
            let window = 0.5
                - 0.5 * (2.0 * std::f64::consts::PI * (tap as f64 + fraction) / taps as f64).cos();
            let value = 2.0 * cutoff * sinc * window;
            *coefficient = value as f32;
            sum += value;
        }
        if sum.abs() > 1e-12 {
            for coefficient in &mut coefficients {
                *coefficient = (*coefficient as f64 / sum) as f32;
            }
        }
        phases.push(coefficients);
    }
    phases
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, seconds: f64, frequency: f64) -> Vec<f32> {
        let count = (rate as f64 * seconds) as usize;
        (0..count)
            .map(|index| {
                (2.0 * std::f64::consts::PI * frequency * index as f64 / rate as f64).sin() as f32
            })
            .collect()
    }

    #[test]
    fn level_is_zero_for_silence() {
        assert_eq!(level(&[0.0; 320]), 0.0);
        assert!(level(&[0.2; 320]) > 0.0);
    }

    #[test]
    fn same_rate_is_passthrough() {
        let mut resampler = Resampler::new(16_000, 16_000);
        let input = vec![0.25f32; 160];
        assert_eq!(resampler.process(&input), input);
    }

    #[test]
    fn downsample_length_is_proportional() {
        let mut resampler = Resampler::new(48_000, 16_000);
        let output = resampler.process(&vec![0.25f32; 4800]);
        assert!(
            (output.len() as i64 - 1600).abs() <= 2,
            "得到 {} 个样本",
            output.len()
        );

        let mut resampler = Resampler::new(44_100, 16_000);
        let output = resampler.process(&vec![0.25f32; 4410]);
        assert!(
            (output.len() as i64 - 1600).abs() <= 2,
            "得到 {} 个样本",
            output.len()
        );
    }

    #[test]
    fn dc_gain_is_unity() {
        let mut resampler = Resampler::new(48_000, 16_000);
        let output = resampler.process(&vec![0.25f32; 4800]);
        // 前几个样本还在滤波器预热，跳过。
        for value in output.iter().skip(50) {
            assert!((*value - 0.25).abs() < 1e-3, "直流增益不为 1：{value}");
        }
    }

    #[test]
    fn chunks_match_one_shot() {
        let input = sine(48_000, 1.0, 440.0);
        let mut whole = Resampler::new(48_000, 16_000);
        let expected = whole.process(&input);

        let mut chunked = Resampler::new(48_000, 16_000);
        let mut actual = Vec::new();
        for chunk in input.chunks(441) {
            actual.extend(chunked.process(chunk));
        }
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected.iter()) {
            assert!((a - b).abs() < 1e-6, "{a} != {b}");
        }
        // 1 kHz 以内的信号降采样后仍有足够能量。
        let rms =
            (actual.iter().map(|value| value * value).sum::<f32>() / actual.len() as f32).sqrt();
        assert!(rms > 0.4, "RMS 太低：{rms}");
    }

    #[test]
    fn reset_clears_history() {
        let mut resampler = Resampler::new(48_000, 16_000);
        let first = resampler.process(&vec![0.5f32; 4800]);
        resampler.reset();
        let second = resampler.process(&vec![0.5f32; 4800]);
        assert_eq!(first.len(), second.len());
    }

    #[test]
    fn non_integer_ratio_is_still_seamless_across_chunks() {
        // 44.1 kHz → 16 kHz 是有理数近似（160/441），分块边界最容易露出接缝。
        let input = sine(44_100, 2.0, 300.0);
        let mut whole = Resampler::new(44_100, 16_000);
        let expected = whole.process(&input);

        let mut chunked = Resampler::new(44_100, 16_000);
        let mut actual = Vec::new();
        // 故意用奇数长度分块，让每块的相位都不同。
        for (index, chunk) in input.chunks(1001).enumerate() {
            let produced = chunked.process(chunk);
            // 每一块都不该一次吐出超过它自己时长对应的样本数太多。
            assert!(
                produced.len() as i64 <= (chunk.len() as i64 * 16 / 44 + 2),
                "第 {index} 块吐出了 {} 个样本",
                produced.len()
            );
            actual.extend(produced);
        }
        assert_eq!(actual.len(), expected.len());
        for (index, (a, b)) in actual.iter().zip(expected.iter()).enumerate() {
            assert!((a - b).abs() < 1e-6, "第 {index} 个样本 {a} != {b}");
        }
    }

    #[test]
    fn dc_holds_steady_across_a_pause() {
        // 暂停时音频管线不再送样本，恢复后重采样器的历史还在：
        // 不管分几次送，直流电平都要稳在 0.25，不能出现台阶。
        let mut resampler = Resampler::new(48_000, 16_000);
        let mut output = resampler.process(&vec![0.25f32; 480]);
        // 模拟暂停：内存里这批样本被丢弃，管线没有任何输入。
        let _dropped = resampler.process(&[]);
        output.extend(resampler.process(&vec![0.25f32; 480]));
        for value in output.iter().skip(50) {
            assert!((*value - 0.25).abs() < 1e-3, "暂停边界后电平跳变：{value}");
        }
    }
}
