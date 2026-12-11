use serde::Serialize;

/// 关闭深度思考的方式。AI 请求必须按平台选择其中一种，且永远不带 max_tokens。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThinkingOff {
    None,
    /// `{"thinking":{"type":"disabled"}}`
    Thinking,
    /// `{"enable_thinking":false}`
    EnableThinking,
}

/// 一个已知的 OpenAI 兼容平台。建议模型只是起点，界面还可以向平台获取模型列表。
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    pub models: &'static [&'static str],
    pub key_url: &'static str,
    pub hint: Option<&'static str>,
    pub default_api_path: Option<&'static str>,
    pub key_optional: bool,
    #[serde(skip)]
    pub thinking_off: ThinkingOff,
    /// 两次请求起点的最小间隔；平台限流紧的一档放宽。
    #[serde(skip)]
    pub spacing_ms: u64,
}

impl ProviderPreset {
    /// 接受服务器地址，也接受完整的 OpenAI 兼容地址；只有根路径时才补上默认路径。
    pub fn normalize_base_url(&self, value: &str) -> String {
        let url = value.trim().trim_end_matches('/');
        if url.is_empty() {
            return String::new();
        }
        if let Some(path) = self.default_api_path {
            if let Ok(parsed) = reqwest::Url::parse(url) {
                if parsed.path() == "/" || parsed.path().is_empty() {
                    return format!("{url}{path}");
                }
            }
        }
        url.to_string()
    }
}

const THINKING: ThinkingOff = ThinkingOff::Thinking;
const ENABLE_THINKING: ThinkingOff = ThinkingOff::EnableThinking;

/// 与现有 C# 版 `Providers.cs` 保持同一组 id、地址和建议模型。
pub static PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        id: "ling",
        name: "蚂蚁百灵 Ling",
        base_url: "https://api.ant-ling.com/v1",
        models: &["Ling-3.1-flash", "Ling-3.0-flash"],
        key_url: "https://chat.ant-ling.com/platform/api",
        hint: Some("额外支持 Ming 自然语音（同声传译播报）"),
        default_api_path: None,
        key_optional: false,
        thinking_off: THINKING,
        spacing_ms: 600,
    },
    ProviderPreset {
        id: "bailian",
        name: "阿里云百炼（通义千问）",
        base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        models: &["qwen-flash", "qwen-plus", "qwen3.7-plus", "qwen3.8-max"],
        key_url: "https://bailian.console.aliyun.com/",
        hint: None,
        default_api_path: None,
        key_optional: false,
        thinking_off: ENABLE_THINKING,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "deepseek",
        name: "DeepSeek",
        base_url: "https://api.deepseek.com/v1",
        models: &["deepseek-flash", "deepseek-v4-pro", "deepseek-chat"],
        key_url: "https://platform.deepseek.com/api_keys",
        hint: None,
        default_api_path: None,
        key_optional: false,
        thinking_off: THINKING,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "ark",
        name: "火山方舟（豆包）",
        base_url: "https://ark.cn-beijing.volces.com/api/v3",
        models: &[
            "doubao-seed-2-1-lite-260915",
            "doubao-seed-2-1-turbo-260628",
            "doubao-seed-2-1-pro-260628",
        ],
        key_url: "https://console.volcengine.com/ark",
        hint: Some("也可以填方舟控制台里以 ep- 开头的接入点 ID"),
        default_api_path: None,
        key_optional: false,
        thinking_off: THINKING,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "ucloud",
        name: "UCloud 模型服务（聚合）",
        base_url: "https://api.modelverse.cn/v1",
        models: &[
            "deepseek-v4.1-flash",
            "qwen3.7-plus",
            "glm-5.3-flash",
            "doubao-seed-2-1-lite-260915",
            "kimi-k3.1-pro",
            "MiniMax-M3",
        ],
        key_url: "https://console.ucloud.cn/",
        hint: Some("一个 key 可用 DeepSeek、千问、GLM、豆包、Kimi 等上百个模型"),
        default_api_path: None,
        key_optional: false,
        thinking_off: THINKING,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "moonshot",
        name: "Kimi（月之暗面）",
        base_url: "https://api.moonshot.cn/v1",
        models: &["kimi-k3", "kimi-k2.6"],
        key_url: "https://platform.moonshot.cn/console/api-keys",
        hint: None,
        default_api_path: None,
        key_optional: false,
        thinking_off: ThinkingOff::None,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "zhipu",
        name: "智谱 GLM",
        base_url: "https://open.bigmodel.cn/api/paas/v4",
        models: &["glm-5.3-flash", "glm-5.3"],
        key_url: "https://open.bigmodel.cn/usercenter/apikeys",
        hint: None,
        default_api_path: None,
        key_optional: false,
        thinking_off: THINKING,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "minimax",
        name: "MiniMax",
        base_url: "https://api.minimaxi.com/v1",
        models: &["MiniMax-M3", "MiniMax-M2.7"],
        key_url: "https://platform.minimaxi.com/",
        hint: None,
        default_api_path: None,
        key_optional: false,
        thinking_off: ThinkingOff::None,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "hunyuan",
        name: "腾讯混元",
        base_url: "https://api.hunyuan.cloud.tencent.com/v1",
        models: &["hunyuan-turbos-latest"],
        key_url: "https://console.cloud.tencent.com/hunyuan",
        hint: None,
        default_api_path: None,
        key_optional: false,
        thinking_off: ThinkingOff::None,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "qianfan",
        name: "百度千帆（文心）",
        base_url: "https://qianfan.baidubce.com/v2",
        models: &[],
        key_url: "https://console.bce.baidu.com/qianfan/",
        hint: Some("填好 key 后点「获取模型列表」"),
        default_api_path: None,
        key_optional: false,
        thinking_off: ThinkingOff::None,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "siliconflow",
        name: "硅基流动",
        base_url: "https://api.siliconflow.cn/v1",
        models: &[],
        key_url: "https://cloud.siliconflow.cn/account/ak",
        hint: Some("填好 key 后点「获取模型列表」"),
        default_api_path: None,
        key_optional: false,
        thinking_off: ENABLE_THINKING,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "openai",
        name: "OpenAI",
        base_url: "https://api.openai.com/v1",
        models: &[],
        key_url: "https://platform.openai.com/api-keys",
        hint: Some("填好 key 后点「获取模型列表」"),
        default_api_path: None,
        key_optional: false,
        thinking_off: ThinkingOff::None,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "openrouter",
        name: "OpenRouter",
        base_url: "https://openrouter.ai/api/v1",
        models: &[],
        key_url: "https://openrouter.ai/keys",
        hint: Some("填好 key 后点「获取模型列表」"),
        default_api_path: None,
        key_optional: false,
        thinking_off: ThinkingOff::None,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "ollama",
        name: "本地 Ollama",
        base_url: "http://localhost:11434/v1",
        models: &[],
        key_url: "https://ollama.com/download",
        hint: Some("支持本机或局域网 Ollama；填 http://localhost:11434 会自动补 /v1"),
        default_api_path: Some("/v1"),
        key_optional: true,
        thinking_off: ThinkingOff::None,
        spacing_ms: 250,
    },
    ProviderPreset {
        id: "custom",
        name: "自定义（OpenAI 兼容）",
        base_url: "",
        models: &[],
        key_url: "",
        hint: Some("任何兼容 OpenAI Chat Completions 的服务：填 Base URL、key 和模型名"),
        default_api_path: None,
        key_optional: false,
        thinking_off: ThinkingOff::None,
        spacing_ms: 250,
    },
];

pub fn find_preset(id: &str) -> &'static ProviderPreset {
    PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .unwrap_or_else(|| PRESETS.last().expect("至少有一个平台预设"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_ids_are_unique() {
        let mut ids: Vec<_> = PRESETS.iter().map(|preset| preset.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), PRESETS.len());
    }

    #[test]
    fn unknown_preset_falls_back_to_custom() {
        assert_eq!(find_preset("not-a-preset").id, "custom");
    }

    #[test]
    fn ollama_server_url_gets_v1() {
        let preset = find_preset("ollama");
        assert_eq!(
            preset.normalize_base_url("http://localhost:11434"),
            "http://localhost:11434/v1"
        );
        assert_eq!(
            preset.normalize_base_url("http://localhost:11434/v1"),
            "http://localhost:11434/v1"
        );
    }
}
