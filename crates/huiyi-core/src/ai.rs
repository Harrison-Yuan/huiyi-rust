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
        return Err(format!("{status} {}", short_error(&text)));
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
        return Err(format!("{status} {}", short_error(&text)));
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
}
