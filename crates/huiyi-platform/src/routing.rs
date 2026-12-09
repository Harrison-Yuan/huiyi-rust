//! 音频设备枚举：给设置页看系统里有没有输入/输出设备，以及有没有虚拟麦克风。
//!
//! 判断“是不是虚拟麦克风”交给 `huiyi_core::routing`，这里只负责用 cpal 列出名字。

use cpal::traits::{DeviceTrait, HostTrait};
use huiyi_core::routing;

/// 当前系统音频设备概况。
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Devices {
    pub input: Vec<String>,
    pub output: Vec<String>,
    pub default_input: Option<String>,
    pub virtual_mic: Option<String>,
}

/// 列出系统音频设备；拿不到时返回空列表。
pub fn devices() -> Devices {
    let host = cpal::default_host();

    let input: Vec<String> = match host.input_devices() {
        Ok(iter) => iter.filter_map(|device| device.name().ok()).collect(),
        Err(_) => Vec::new(),
    };
    let output: Vec<String> = match host.output_devices() {
        Ok(iter) => iter.filter_map(|device| device.name().ok()).collect(),
        Err(_) => Vec::new(),
    };
    let default_input = host
        .default_input_device()
        .and_then(|device| device.name().ok());
    let virtual_mic = routing::find_virtual_mic(&input).cloned();

    Devices {
        input,
        output,
        default_input,
        virtual_mic,
    }
}
