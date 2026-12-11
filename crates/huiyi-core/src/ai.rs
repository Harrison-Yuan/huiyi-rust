use crate::providers::ThinkingOff;
use crate::settings::AiProvider;
use serde_json::{json, Value};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const USER_AGENT: &str = "HuiYi-Rust/0.1";

/// 同时在飞的请求上限。本地模型一次只答一个，云端给三个也够用；
/// 再多平台容易限流，排在后面的请求等超时反而更糟。
const MAX_IN_FLIGHT: usize = 3;

/// 请求的紧急程度：同传播报最急，整句翻译次之，纪要可以等。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Speak,
    Translate,
    Notes,
}

#[derive(Default)]
struct GateState {
    in_flight: usize,
    last_start: Option<Instant>,
    spacing: Duration,
    seq: u64,
    /// 已登记、还没拿到名额的请求；按 (紧急程度, 到达顺序) 排队。
    waiting: Vec<(Priority, u64)>,
}

/// 请求起点的闸门：按平台间隔放行，最急的先开始，最多 `MAX_IN_FLIGHT` 个在飞。
///
/// 参考实现 `Ai.cs` 的 `Acquire`/`Release`：本地模型被并发压垮时，
/// 排在后面的请求会在自己那边超时，不如我们这里先排队。
struct Gate {
    state: Mutex<GateState>,
    ready: Condvar,
}

impl Gate {
    const fn new() -> Self {
        Self {
            state: Mutex::new(GateState {
                in_flight: 0,
                last_start: None,
                spacing: Duration::from_millis(0),
                seq: 0,
                waiting: Vec::new(),
            }),
            ready: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn acquire(&self, priority: Priority, spacing: Duration) -> Permit<'_> {
        let mut state = self.lock();
        state.spacing = spacing;
        state.seq += 1;
        let me = (priority, state.seq);
        state.waiting.push(me);
        loop {
            let now = Instant::now();
            let ready_at = state
                .last_start
                .map(|last| last + state.spacing)
                .unwrap_or(now);
            if state.in_flight < MAX_IN_FLIGHT
                && now >= ready_at
                && most_urgent(&state.waiting) == Some(me)
            {
                state.waiting.retain(|waiter| *waiter != me);
                state.in_flight += 1;
                state.last_start = Some(now);
                return Permit { gate: self };
            }
            // 有空位只是还没轮到或间隔没到，按时差等；位置满了就等有人释放。
            let wait = if state.in_flight < MAX_IN_FLIGHT && now < ready_at {
                ready_at - now
            } else {
                Duration::from_millis(50)
            };
            state = self
                .ready
                .wait_timeout(state, wait)
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
    }

    fn release(&self) {
        {
            let mut state = self.lock();
            state.in_flight = state.in_flight.saturating_sub(1);
        }
        self.ready.notify_all();
    }
}

/// 排队里最该先开始的：越急越靠前，同级按到达顺序。
fn most_urgent(waiting: &[(Priority, u64)]) -> Option<(Priority, u64)> {
    waiting
        .iter()
        .copied()
        .min_by_key(|(priority, seq)| (*priority, *seq))
}

static GATE: Gate = Gate::new();

/// 拿到一个在飞名额；请求结束（成功、失败或 panic）自动放回。
struct Permit<'a> {
    gate: &'a Gate,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.gate.release();
    }
}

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
/// 不带 `max_tokens`，按平台关闭 thinking；请求起点过闸门排队。
pub fn chat(
    provider: &AiProvider,
    key: Option<&str>,
    system: &str,
    user: &str,
    timeout: Duration,
    priority: Priority,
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
    let _permit = GATE.acquire(
        priority,
        Duration::from_millis(provider.info().spacing_ms),
    );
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

    #[test]
    fn presets_space_requests_by_platform() {
        assert_eq!(find_preset("ling").spacing_ms, 600);
        assert_eq!(find_preset("deepseek").spacing_ms, 250);
    }

    #[test]
    fn most_urgent_goes_first_same_priority_by_arrival() {
        let waiting = [
            (Priority::Notes, 1),
            (Priority::Translate, 2),
            (Priority::Speak, 3),
            (Priority::Translate, 4),
        ];
        assert_eq!(most_urgent(&waiting), Some((Priority::Speak, 3)));
        let waiting = [(Priority::Notes, 5), (Priority::Translate, 6)];
        assert_eq!(most_urgent(&waiting), Some((Priority::Translate, 6)));
        assert_eq!(most_urgent(&[]), None);
    }

    #[test]
    fn gate_spaces_request_starts() {
        let gate = Gate::new();
        let spacing = Duration::from_millis(80);
        let started = Instant::now();
        let first = gate.acquire(Priority::Translate, spacing);
        let second = gate.acquire(Priority::Translate, spacing);
        let third = gate.acquire(Priority::Translate, spacing);
        // 三个名额够，但起点之间要按平台间隔排开。
        assert!(started.elapsed() >= spacing * 2);
        drop((first, second, third));
    }

    #[test]
    fn gate_holds_a_fourth_request_until_a_slot_frees() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let gate = Arc::new(Gate::new());
        let permits: Vec<_> = (0..MAX_IN_FLIGHT)
            .map(|_| gate.acquire(Priority::Translate, Duration::ZERO))
            .collect();
        let started = Arc::new(AtomicBool::new(false));
        let waiting = {
            let gate = Arc::clone(&gate);
            let started = Arc::clone(&started);
            std::thread::spawn(move || {
                let _permit = gate.acquire(Priority::Notes, Duration::ZERO);
                started.store(true, Ordering::SeqCst);
            })
        };
        std::thread::sleep(Duration::from_millis(100));
        assert!(!started.load(Ordering::SeqCst), "位置满了还放行");
        drop(permits);
        waiting.join().expect("等待线程没结束");
        assert!(started.load(Ordering::SeqCst), "腾出位置后没放行");
    }
}
