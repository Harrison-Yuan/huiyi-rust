use crate::providers::ThinkingOff;
use crate::settings::AiProvider;
use serde_json::{json, Value};
use std::time::Duration;

const USER_AGENT: &str = "HuiYi-Rust/0.1";

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|error| format!("无法创建 HTTP 客户端：{error}"))
}

/// 构造请求体：内容走消息，不带 max_tokens，并按平台关闭深度思考。
pub fn chat_body(model: &str, messages: Value, preset: &crate::providers::ProviderPreset) -> Value {
    let mut body = json!({
        "model": model,
        "messages": messages,
        "stream": false,
    });
    match preset.thinking_off {
        ThinkingOff::None => {}
        ThinkingOff::Thinking => {
            body["thinking"] = json!({ "type": "disabled" });
        }
        ThinkingOff::EnableThinking => {
            body["enable_thinking"] = json!(false);
        }
    }
    body
}

/// 用最便宜的一次请求确认 Base URL、模型和密钥可用。
pub async fn check_provider(provider: &AiProvider, key: Option<&str>) -> Result<(), String> {
    let base = provider.normalized_base_url();
    if base.is_empty() {
        return Err("还没有填 Base URL".into());
    }
    if provider.model.trim().is_empty() {
        return Err("还没有填模型名".into());
    }
    if key.map(str::trim).unwrap_or("").is_empty() && !provider.info().key_optional {
        return Err("还没有填 API Key".into());
    }

    let body = chat_body(
        &provider.model,
        json!([{ "role": "user", "content": "hi" }]),
        provider.info(),
    );
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));
    let mut request = client()?
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&body);
    if let Some(key) = key.map(str::trim).filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }

    let response = request
        .send()
        .await
        .map_err(|error| format!("网络错误：{error}"))?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        return Err(friendly_error(status, &text));
    }
    Ok(())
}

/// 获取平台当前可用的模型列表；不同平台的返回字段不完全一致，这里只取 `data[].id`。
pub async fn list_models(provider: &AiProvider, key: Option<&str>) -> Result<Vec<String>, String> {
    let base = provider.normalized_base_url();
    if base.is_empty() {
        return Err("还没有填 Base URL".into());
    }
    let url = format!("{}/models", base.trim_end_matches('/'));
    let mut request = client()?.get(url);
    if let Some(key) = key.map(str::trim).filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .await
        .map_err(|error| format!("网络错误：{error}"))?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        return Err(friendly_error(status, &text));
    }
    let value: Value = response
        .json()
        .await
        .map_err(|error| format!("返回的不是 JSON：{error}"))?;
    let mut models: Vec<String> = value
        .get("data")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("id").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    models.sort();
    models.dedup();
    if models.is_empty() {
        return Err("平台没有返回模型列表".into());
    }
    Ok(models)
}

/// 配置齐全（有地址、模型，且有密钥或该平台密钥可选）才去请求。
pub fn usable(provider: &AiProvider, key: Option<&str>) -> bool {
    if provider.normalized_base_url().is_empty() || provider.model.trim().is_empty() {
        return false;
    }
    let has_key = key
        .map(str::trim)
        .map(|key| !key.is_empty())
        .unwrap_or(false);
    has_key || provider.info().key_optional
}

/// 同步调用（给翻译、纪要的后台线程用）：内容走 system message，
/// 不带 `max_tokens`，按平台关闭 thinking。
pub fn chat(
    provider: &AiProvider,
    key: Option<&str>,
    system: &str,
    user: &str,
    timeout: Duration,
) -> Result<String, String> {
    if !usable(provider, key) {
        return Err("AI 服务未配置".into());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|error| format!("无法创建 HTTP 客户端：{error}"))?;
    let body = chat_body(
        &provider.model,
        json!([
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]),
        provider.info(),
    );
    let url = format!(
        "{}/chat/completions",
        provider.normalized_base_url().trim_end_matches('/')
    );
    let mut request = client
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&body);
    if let Some(key) = key.map(str::trim).filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .map_err(|error| format!("网络错误：{error}"))?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let text = response.text().unwrap_or_default();
        return Err(friendly_error(status, &text));
    }
    let value: Value = response
        .json()
        .map_err(|error| format!("返回的不是 JSON：{error}"))?;
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if content.is_empty() {
        return Err("模型没有返回内容".into());
    }
    Ok(content)
}

/// 把 HTTP 状态翻成人话：密钥、权限、限流、模型名各有各的提示。
///
/// 平台自己的 message 仍然附在后面，方便排查；但不把密钥或请求头带出去。
pub fn friendly_error(status: u16, text: &str) -> String {
    let detail = short_error(text);
    match status {
        401 | 403 => format!("密钥无效或没有权限（{status}）：{detail}"),
        404 => format!("接口地址或模型名不对（404）：{detail}"),
        408 => "请求超时，检查网络后重试".to_string(),
        429 => format!("请求太频繁或额度用尽（429）：{detail}"),
        500..=599 => format!("服务端暂时不可用（{status}），稍后再试"),
        _ => format!("{status} {detail}"),
    }
}

/// 从平台错误 JSON 里取一句短说明；不包含请求头或密钥。
fn short_error(text: &str) -> String {
    let value = serde_json::from_str::<Value>(text).ok();
    let message = value
        .as_ref()
        .and_then(|value| {
            value
                .get("error")
                .and_then(|error| error.get("message"))
                .or_else(|| value.get("message"))
                .and_then(Value::as_str)
        })
        .unwrap_or(text);
    let message = message.trim().replace('\r', " ").replace('\n', " ");
    if message.is_empty() {
        return "请求失败".into();
    }
    message.chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::find_preset;

    #[test]
    fn chat_body_never_carries_max_tokens() {
        let preset = find_preset("deepseek");
        let body = chat_body("deepseek-flash", json!([]), preset);
        assert!(body.get("max_tokens").is_none());
        assert!(body.get("max_completion_tokens").is_none());
        assert_eq!(body["thinking"]["type"], "disabled");
    }

    #[test]
    fn chat_body_uses_the_platform_thinking_switch() {
        let preset = find_preset("bailian");
        let body = chat_body("qwen-flash", json!([]), preset);
        assert_eq!(body["enable_thinking"], false);
        assert!(body.get("thinking").is_none());
    }

    #[test]
    fn short_error_extracts_provider_message() {
        let text = r#"{"error":{"message":"invalid api key"}}"#;
        assert_eq!(short_error(text), "invalid api key");
    }

    #[test]
    fn friendly_error_says_what_to_fix() {
        let body = r#"{"error":{"message":"invalid api key"}}"#;
        assert!(friendly_error(401, body).contains("密钥无效"));
        assert!(friendly_error(403, "").contains("没有权限"));
        assert!(friendly_error(404, "").contains("模型名"));
        assert!(friendly_error(429, body).contains("太频繁"));
        assert!(friendly_error(503, "").contains("服务端暂时不可用"));
        assert_eq!(friendly_error(418, ""), "418 请求失败");
        // 超时不该把空 detail 拼进去。
        assert_eq!(friendly_error(408, ""), "请求超时，检查网络后重试");
    }

    #[test]
    fn every_preset_follows_the_request_rules() {
        // 平台表是手写的，新增预设时最容易漏掉「不带 max_tokens / 关思考」。
        for preset in crate::providers::PRESETS {
            let body = chat_body(
                "test-model",
                json!([{ "role": "user", "content": "hi" }]),
                preset,
            );
            assert!(
                body.get("max_tokens").is_none(),
                "{} 带上了 max_tokens",
                preset.id
            );
            assert!(
                body.get("max_completion_tokens").is_none(),
                "{} 带上了 max_completion_tokens",
                preset.id
            );
            assert_eq!(body["stream"], false, "{} 应该是非流式", preset.id);
            assert_eq!(body["model"], "test-model", "{} 没带模型名", preset.id);
            assert_eq!(body["messages"][0]["content"], "hi", "{} 丢了消息", preset.id);
            match preset.thinking_off {
                ThinkingOff::None => {
                    assert!(body.get("thinking").is_none(), "{} 多带了 thinking", preset.id);
                    assert!(
                        body.get("enable_thinking").is_none(),
                        "{} 多带了 enable_thinking",
                        preset.id
                    );
                }
                ThinkingOff::Thinking => {
                    assert_eq!(
                        body["thinking"]["type"], "disabled",
                        "{} 没关思考",
                        preset.id
                    );
                }
                ThinkingOff::EnableThinking => {
                    assert_eq!(
                        body["enable_thinking"], false,
                        "{} 没关思考",
                        preset.id
                    );
                }
            }
        }
    }
}
