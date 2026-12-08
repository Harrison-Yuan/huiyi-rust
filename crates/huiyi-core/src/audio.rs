/// 流式线性重采样。第一版先用它把 48 kHz 系统声音降到 16 kHz，后续可换成多相 FIR。
pub struct LinearResampler {
    input_rate: u32,
    output_rate: u32,
    step: f64,
    position: f64,
    buffer: Vec<f32>,
}

impl LinearResampler {
    pub fn new(input_rate: u32, output_rate: u32) -> Self {
        assert!(input_rate > 0 && output_rate > 0, "采样率必须大于 0");
        Self {
            input_rate,
            output_rate,
            step: input_rate as f64 / output_rate as f64,
            position: 0.0,
            buffer: Vec::with_capacity(4096),
        }
    }

    pub fn input_rate(&self) -> u32 {
        self.input_rate
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }

    /// 连续送入任意长度的块，返回这一块能产生的输出；内部保留跨块的历史。
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if self.input_rate == self.output_rate {
            return input.to_vec();
        }
        self.buffer.extend_from_slice(input);
        let mut output = Vec::with_capacity(
            ((self.buffer.len() as f64 - self.position) / self.step).max(0.0) as usize + 1,
        );
        while self.position + 1.0 < self.buffer.len() as f64 {
            let index = self.position.floor() as usize;
            let fraction = self.position - index as f64;
            let left = self.buffer[index] as f64;
            let right = self.buffer[index + 1] as f64;
            output.push((left * (1.0 - fraction) + right * fraction) as f32);
            self.position += self.step;
        }
        let consumed = self.position.floor() as usize;
        if consumed > 0 {
            self.buffer.drain(..consumed);
            self.position -= consumed as f64;
        }
        output
    }

    /// 丢掉内部历史，例如重新打开设备后。
    pub fn reset(&mut self) {
        self.buffer.clear();
        self.position = 0.0;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsamples_length_proportionally() {
        let mut resampler = LinearResampler::new(48_000, 16_000);
        let input = vec![0.25f32; 4800];
        let output = resampler.process(&input);
        assert!((output.len() as i64 - 1600).abs() <= 2);
        assert!(output.iter().all(|value| (*value - 0.25).abs() < 1e-5));
    }

    #[test]
    fn keeps_state_across_chunks() {
        let mut resampler = LinearResampler::new(48_000, 16_000);
        let mut total = 0;
        for _ in 0..10 {
            total += resampler.process(&vec![0.0f32; 480]).len();
        }
        assert!((total as i64 - 1600).abs() <= 5);
    }

    #[test]
    fn level_is_zero_for_silence() {
        assert_eq!(level(&[0.0; 320]), 0.0);
        assert!(level(&[0.2; 320]) > 0.0);
    }
}
