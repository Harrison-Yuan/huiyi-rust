//! 字幕翻译：优先用用户的 AI 服务；没有或失败时走免费机器翻译。
//!
//! 机器翻译源都是各网页/插件自己在用的公开接口，可能限流，所以 `auto` 按顺序尝试，
//! 哪个失败就先休息一会儿，下次从下一个开始。参考实现：
//! `huiyi/src/HuiYi.Core/Translator.cs`、`MachineTranslators.cs`、`Languages.cs`。

use crate::ai;
use crate::log;
use crate::settings::AiProvider;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// `auto`：按顺序试所有免费翻译源。
pub const AUTO: &str = "auto";
/// 用户选择让 AI 也翻译正在说的话。
pub const AI: &str = "ai";

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36";

/// 翻译用途：草稿更短超时；按住说话的同传要等得起，给足时间。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Draft,
    Sentence,
    /// 同传播报：拿到译文的用时决定对方等多久，所以优先级最高。
    Speak,
}

impl Kind {
    fn timeout(self) -> Duration {
        match self {
            Kind::Draft => Duration::from_secs(4),
            Kind::Sentence => Duration::from_secs(6),
            Kind::Speak => Duration::from_secs(10),
        }
    }

    fn priority(self) -> ai::Priority {
        match self {
            Kind::Speak => ai::Priority::Speak,
            Kind::Sentence | Kind::Draft => ai::Priority::Translate,
        }
    }
}

/// "zh-CN" 与 "zh-TW" 是同一种口语：中文不需要再翻译成中文。
pub fn same_language(a: &str, b: &str) -> bool {
    fn base(code: &str) -> &str {
        if code.starts_with("zh") || code == "yue" {
            "zh"
        } else {
            code.split('-').next().unwrap_or(code)
        }
    }
    base(a) == base(b)
}

/// CJK 文本拼接不加空格。
pub fn joiner(code: &str) -> &'static str {
    if code.starts_with("zh") || code == "ja" || code == "yue" {
        ""
    } else {
        " "
    }
}

pub fn english_name(code: &str) -> &str {
    match code {
        "zh-CN" => "Simplified Chinese",
        "zh-TW" => "Traditional Chinese",
        "yue" => "Cantonese",
        "en" => "English",
        "ja" => "Japanese",
        "ko" => "Korean",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "it" => "Italian",
        "ar" => "Arabic",
        "th" => "Thai",
        "vi" => "Vietnamese",
        "hi" => "Hindi",
        "uk" => "Ukrainian",
        "tr" => "Turkish",
        "pl" => "Polish",
        "nl" => "Dutch",
        "id" => "Indonesian",
        "auto" => "the spoken language",
        _ => code,
    }
}

/// 文本里的 CJK 字数与字母总数。
pub fn cjk_share(text: &str) -> (usize, usize) {
    let mut cjk = 0;
    let mut letters = 0;
    for ch in text.chars() {
        if !ch.is_alphabetic() {
            continue;
        }
        letters += 1;
        let value = ch as u32;
        if (0x3040..=0x9FFF).contains(&value) || (0xAC00..=0xD7AF).contains(&value) {
            cjk += 1;
        }
    }
    (cjk, letters)
}

/// 翻出来的文字是否真的在目标语言里；不把原文说进会议靠它兜底。
pub fn looks_translated(original: &str, translation: &str, target: &str) -> bool {
    if translation.is_empty() || translation == original {
        return false;
    }
    let (cjk, letters) = cjk_share(translation);
    if letters == 0 {
        return false;
    }
    if target == "ru" {
        return translation
            .chars()
            .any(|c| ('\u{0400}'..='\u{04FF}').contains(&c));
    }
    let wants_cjk = target.starts_with("zh") || target == "ja" || target == "ko";
    if wants_cjk {
        cjk > 0
    } else {
        cjk * 2 <= letters
    }
}

/// AI 服务的调用配置；没有配置齐全时翻译只会走免费源。
#[derive(Clone, Debug)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub key: Option<String>,
}

impl AiConfig {
    pub fn usable(&self) -> bool {
        ai::usable(&self.provider, self.key.as_deref())
    }
}

struct BingSession {
    ig: String,
    key: String,
    token: String,
    until: Instant,
}

/// 翻译器；内部保存各机器源的退避状态，可跨线程共享。
pub struct Translator {
    preference: String,
    ai: Option<AiConfig>,
    http: reqwest::blocking::Client,
    resting: Mutex<HashMap<&'static str, (Instant, f64)>>,
    bing: Mutex<Option<BingSession>>,
}

impl Translator {
    pub fn new(preference: impl Into<String>, ai: Option<AiConfig>) -> Self {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(5))
            .user_agent(USER_AGENT)
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Self {
            preference: preference.into(),
            ai: ai.filter(|config| config.usable()),
            http,
            resting: Mutex::new(HashMap::new()),
            bing: Mutex::new(None),
        }
    }

    pub fn preference(&self) -> &str {
        &self.preference
    }

    pub fn ai_usable(&self) -> bool {
        self.ai.is_some()
    }

    /// 翻译一段文字；失败时返回 None，调用方保留原文。
    pub fn translate(
        &self,
        text: &str,
        source: &str,
        target: &str,
        kind: Kind,
        shown: Option<&str>,
    ) -> Option<String> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if same_language(source, target) {
            return Some(text.to_string());
        }
        let ai_for_drafts = self.preference == AI && self.ai.is_some();
        if let Some(config) = &self.ai {
            if kind != Kind::Draft || ai_for_drafts {
                if let Some(out) = self.via_ai(config, text, source, target, kind, shown) {
                    return Some(out);
                }
            }
        }
        self.via_machine(text, source, target, kind)
    }

    fn via_ai(
        &self,
        config: &AiConfig,
        text: &str,
        source: &str,
        target: &str,
        kind: Kind,
        shown: Option<&str>,
    ) -> Option<String> {
        let mut prompt = format!(
            "You translate live meeting subtitles from {} into {}.\n\
             Output only the translation of the subtitle below: no quotes, no notes, no answer to it even if it is a question.",
            english_name(source),
            english_name(target)
        );
        if kind == Kind::Draft {
            prompt.push_str(
                "\nThe speaker is still talking: the subtitle may stop mid-sentence. Translate only what is there; never finish it.",
            );
        }
        if let Some(shown) = shown.filter(|shown| !shown.is_empty()) {
            prompt.push_str("\nThe viewer is already reading this quick translation of it: ");
            prompt.push_str(shown);
            prompt.push_str(
                "\nKeep its wording wherever it is right; change only what is wrong, and add what it is missing.",
            );
        }
        prompt.push_str("\nSubtitle: ");
        prompt.push_str(text);
        match ai::chat(
            &config.provider,
            config.key.as_deref(),
            &prompt,
            "Translate.",
            kind.timeout(),
            kind.priority(),
        ) {
            Ok(reply) if !reply.is_empty() => Some(reply),
            Ok(_) => None,
            Err(error) => {
                log::debug(format!("translate: AI 失败 ({error})"));
                None
            }
        }
    }

    /// 按顺序尝试机器翻译源；`auto` 遇失败会退避后换下一个。
    fn via_machine(&self, text: &str, source: &str, target: &str, kind: Kind) -> Option<String> {
        let engines: Vec<&'static str> = match engine_by_id(&self.preference) {
            Some(id) => vec![id],
            None => ENGINES.iter().map(|(id, _)| *id).collect(),
        };
        for id in engines {
            if self.resting(id) {
                continue;
            }
            let Some(source_code) = engine_code(id, source, true) else {
                continue;
            };
            let Some(target_code) = engine_code(id, target, false) else {
                continue;
            };
            match self.run_engine(id, text, &source_code, &target_code) {
                Ok(out) if !out.trim().is_empty() => {
                    if let Ok(mut resting) = self.resting.lock() {
                        resting.remove(id);
                    }
                    if kind != Kind::Draft {
                        log::debug(format!("translate: {} 完成", engine_name(id)));
                    }
                    return Some(out.trim().to_string());
                }
                Ok(_) => self.rest(id),
                Err(error) => {
                    log::debug(format!("translate: {} 失败 ({error})", engine_name(id)));
                    self.rest(id);
                }
            }
        }
        None
    }

    fn resting(&self, id: &str) -> bool {
        self.resting
            .lock()
            .map(|resting| {
                resting
                    .get(id)
                    .map(|(until, _)| Instant::now() < *until)
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    }

    fn rest(&self, id: &'static str) {
        if let Ok(mut resting) = self.resting.lock() {
            let backoff = resting
                .get(id)
                .map(|(_, previous)| (*previous * 2.0).min(300.0))
                .unwrap_or(15.0);
            resting.insert(
                id,
                (Instant::now() + Duration::from_secs_f64(backoff), backoff),
            );
        }
    }

    fn run_engine(
        &self,
        id: &'static str,
        text: &str,
        source: &str,
        target: &str,
    ) -> Result<String, String> {
        match id {
            "google" => self.google(text, source, target),
            "transmart" => self.transmart(text, source, target),
            "volcengine" => self.volcengine(text, source, target),
            "yandex" => self.yandex(text, source, target),
            "bing" => self.bing(text, source, target),
            other => Err(format!("未知翻译源 {other}")),
        }
    }

    fn google(&self, text: &str, source: &str, target: &str) -> Result<String, String> {
        let response = self
            .http
            .get("https://translate.googleapis.com/translate_a/single")
            .query(&[
                ("client", "gtx"),
                ("dt", "t"),
                ("sl", source),
                ("tl", target),
                ("q", text),
            ])
            .send()
            .map_err(|error| error.to_string())?;
        let value = json_of(response, "google")?;
        let mut parts = String::new();
        if let Some(segments) = value.get(0).and_then(Value::as_array) {
            for segment in segments {
                if let Some(piece) = segment.get(0).and_then(Value::as_str) {
                    parts.push_str(piece);
                }
            }
        }
        if parts.is_empty() {
            return Err("google: 没有译文".into());
        }
        Ok(parts)
    }

    fn transmart(&self, text: &str, source: &str, target: &str) -> Result<String, String> {
        let client = format!(
            "browser-chrome-130.0.0-Mac-{}-{}",
            uuid::Uuid::new_v4(),
            chrono::Utc::now().timestamp_millis()
        );
        let body = json!({
            "header": { "fn": "auto_translation", "client_key": client },
            "type": "plain",
            "model_category": "normal",
            "source": { "lang": source, "text_list": [text] },
            "target": { "lang": target }
        });
        let response = self
            .http
            .post("https://transmart.qq.com/api/imt")
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .map_err(|error| error.to_string())?;
        let value = json_of(response, "transmart")?;
        let Some(list) = value.get("auto_translation").and_then(Value::as_array) else {
            return Err("transmart: 没有译文".into());
        };
        let out: String = list
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("");
        if out.is_empty() {
            return Err("transmart: 没有译文".into());
        }
        Ok(out)
    }

    fn volcengine(&self, text: &str, source: &str, target: &str) -> Result<String, String> {
        let body = json!({
            "source_language": source,
            "target_language": target,
            "text": text
        });
        let response = self
            .http
            .post("https://translate.volcengine.com/crx/translate/v1/")
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .map_err(|error| error.to_string())?;
        let value = json_of(response, "volcengine")?;
        value
            .get("translation")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "volcengine: 没有译文".into())
    }

    fn yandex(&self, text: &str, source: &str, target: &str) -> Result<String, String> {
        let id = format!("{}-0-0", uuid::Uuid::new_v4().simple());
        let lang = if source.is_empty() {
            target.to_string()
        } else {
            format!("{source}-{target}")
        };
        let response = self
            .http
            .post("https://translate.yandex.net/api/v1/tr.json/translate")
            .query(&[("id", id.as_str()), ("srv", "android")])
            .form(&[("text", text), ("lang", lang.as_str())])
            .send()
            .map_err(|error| error.to_string())?;
        let value = json_of(response, "yandex")?;
        let out: String = value
            .get("text")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if out.is_empty() {
            return Err("yandex: 没有译文".into());
        }
        Ok(out)
    }

    fn bing(&self, text: &str, source: &str, target: &str) -> Result<String, String> {
        let (ig, key, token) = self.bing_session()?;
        let response = self
            .http
            .post("https://www.bing.com/ttranslatev3")
            .query(&[
                ("isVertical", "1"),
                ("IG", ig.as_str()),
                ("IID", "translator.5028"),
            ])
            .form(&[
                ("fromLang", source),
                ("to", target),
                ("text", text),
                ("token", token.as_str()),
                ("key", key.as_str()),
            ])
            .send()
            .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let body = response.text().map_err(|error| error.to_string())?;
        if status != 200 {
            return Err(format!("bing: HTTP {status}"));
        }
        let value: Value = serde_json::from_str(&body).map_err(|error| format!("bing: {error}"))?;
        let Some(items) = value.as_array() else {
            // 会话过期时返回的是错误对象，清掉下次重新取。
            if let Ok(mut session) = self.bing.lock() {
                *session = None;
            }
            return Err("bing: 会话已过期".into());
        };
        let out = items
            .first()
            .and_then(|item| item.get("translations"))
            .and_then(Value::as_array)
            .and_then(|translations| translations.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if out.is_empty() {
            return Err("bing: 没有译文".into());
        }
        Ok(out)
    }

    fn bing_session(&self) -> Result<(String, String, String), String> {
        {
            let session = self.bing.lock().map_err(|_| "bing: 状态被占用")?;
            if let Some(session) = session.as_ref() {
                if Instant::now() < session.until {
                    return Ok((
                        session.ig.clone(),
                        session.key.clone(),
                        session.token.clone(),
                    ));
                }
            }
        }
        let response = self
            .http
            .get("https://www.bing.com/translator")
            .send()
            .map_err(|error| error.to_string())?;
        let page = text_of(response, "bing")?;
        let ig = Regex::new(r#"IG:"([^"]+)""#)
            .map_err(|error| error.to_string())?
            .captures(&page)
            .and_then(|captures| captures.get(1))
            .map(|matched| matched.as_str().to_string())
            .ok_or("bing: 页面里没有会话")?;
        let abuse = Regex::new(r#"params_AbusePreventionHelper\s*=\s*\[(\d+),"([^"]+)""#)
            .map_err(|error| error.to_string())?;
        let captures = abuse.captures(&page).ok_or("bing: 页面里没有令牌")?;
        let key = captures
            .get(1)
            .map(|matched| matched.as_str().to_string())
            .unwrap_or_default();
        let token = captures
            .get(2)
            .map(|matched| matched.as_str().to_string())
            .unwrap_or_default();
        if let Ok(mut session) = self.bing.lock() {
            *session = Some(BingSession {
                ig: ig.clone(),
                key: key.clone(),
                token: token.clone(),
                until: Instant::now() + Duration::from_secs(50 * 60),
            });
        }
        Ok((ig, key, token))
    }
}

fn json_of(response: reqwest::blocking::Response, who: &str) -> Result<Value, String> {
    let text = text_of(response, who)?;
    serde_json::from_str(&text).map_err(|error| format!("{who}: {error}"))
}

fn text_of(response: reqwest::blocking::Response, who: &str) -> Result<String, String> {
    let status = response.status();
    let text = response.text().map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(format!("{who}: HTTP {}", status.as_u16()));
    }
    Ok(text)
}

const ENGINES: [(&str, &str); 5] = [
    ("volcengine", "火山翻译"),
    ("yandex", "Yandex 翻译"),
    ("transmart", "腾讯交互翻译"),
    ("google", "Google 翻译"),
    ("bing", "必应翻译"),
];

fn engine_by_id(id: &str) -> Option<&'static str> {
    ENGINES
        .iter()
        .find(|(engine, _)| *engine == id)
        .map(|(engine, _)| *engine)
}

fn engine_name(id: &str) -> &str {
    ENGINES
        .iter()
        .find(|(engine, _)| *engine == id)
        .map(|(_, name)| *name)
        .unwrap_or(id)
}

/// 把我们用的语言码换成各翻译源自己的；None 表示该源不支持这门语言。
fn engine_code(engine: &str, code: &str, source: bool) -> Option<String> {
    let mapped = match engine {
        "google" => code,
        "transmart" => match code {
            "zh-CN" => "zh",
            "zh-TW" => "zh-TW",
            "yue" => return None,
            "auto" if source => "auto",
            "auto" => return None,
            other => other,
        },
        "volcengine" => match code {
            "zh-CN" => "zh",
            "zh-TW" => "zh-Hant",
            "yue" | "auto" if source => "",
            "yue" | "auto" => return None,
            other => other,
        },
        "yandex" => match code {
            "zh-CN" => "zh",
            "zh-TW" if source => "zh",
            "zh-TW" => return None,
            "yue" => "zh",
            "auto" if source => "",
            "auto" => return None,
            other => other,
        },
        "bing" => match code {
            "zh-CN" => "zh-Hans",
            "zh-TW" => "zh-Hant",
            "auto" if source => "auto-detect",
            "auto" => return None,
            other => other,
        },
        _ => return None,
    };
    Some(mapped.to_string())
}

/// 一个翻译任务：正式句子写回逐字稿，草稿只更新界面。
#[derive(Clone, Debug)]
pub enum JobKind {
    Line { line_id: String, target: String },
    Draft { seq: u64, target: String },
}

#[derive(Clone, Debug)]
pub struct Job {
    pub kind: JobKind,
    pub text: String,
    pub source: String,
    pub shown: Option<String>,
}

#[derive(Clone, Debug)]
pub struct JobResult {
    pub kind: JobKind,
    pub text: Option<String>,
}

/// 待翻译队列：整句先翻，草稿只留最新一条。
///
/// 整句要写回逐字稿，不能被正在说话的草稿拖住；草稿只影响正在说的那一行，
/// 留旧的那条没有意义。整句进来时把排着的草稿丢掉，也少发一次注定过时的请求。
#[derive(Default)]
struct Pending {
    lines: VecDeque<Job>,
    draft: Option<Job>,
    closed: bool,
}

impl Pending {
    /// 入队；被挤掉的草稿返回给调用方补一条「跳过」结果。
    fn push(&mut self, job: Job) -> Option<Job> {
        match job.kind {
            JobKind::Line { .. } => {
                self.lines.push_back(job);
                self.draft.take()
            }
            JobKind::Draft { .. } => {
                self.draft = Some(job);
                None
            }
        }
    }

    fn next(&mut self) -> Option<Job> {
        self.lines.pop_front().or_else(|| self.draft.take())
    }
}

type Queue = Arc<(Mutex<Pending>, Condvar)>;

/// 后台翻译线程：整句优先，一次只翻一条，结果放在共享队列里由会议控制器取走。
pub struct TranslationWorker {
    queue: Queue,
    worker: Option<JoinHandle<()>>,
    results: Arc<Mutex<Vec<JobResult>>>,
}

impl TranslationWorker {
    pub fn start(translator: Translator) -> Self {
        let queue: Queue = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let results = Arc::new(Mutex::new(Vec::new()));
        let worker_queue = Arc::clone(&queue);
        let worker_results = Arc::clone(&results);
        let worker = thread::Builder::new()
            .name("huiyi-translate".into())
            .spawn(move || run_translator(worker_queue, translator, worker_results))
            .ok();
        Self {
            queue,
            worker,
            results,
        }
    }

    pub fn submit(&self, job: Job) {
        let (lock, ready) = &*self.queue;
        let mut pending = lock.lock().unwrap_or_else(|error| error.into_inner());
        if pending.closed {
            return;
        }
        let dropped = pending.push(job);
        ready.notify_one();
        drop(pending);
        if let Some(job) = dropped {
            // 给被丢掉的草稿回一条空结果，会议控制器才能把「草稿在飞」的标记放下。
            if let Ok(mut results) = self.results.lock() {
                results.push(JobResult {
                    kind: job.kind,
                    text: None,
                });
            }
        }
    }

    pub fn drain(&self) -> Vec<JobResult> {
        match self.results.lock() {
            Ok(mut results) => std::mem::take(&mut *results),
            Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
        }
    }

    /// 结束：等队列里的句子翻完（停止会议时用）。
    pub fn finish(&mut self) {
        {
            let (lock, ready) = &*self.queue;
            let mut pending = lock.lock().unwrap_or_else(|error| error.into_inner());
            pending.closed = true;
            ready.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for TranslationWorker {
    fn drop(&mut self) {
        self.finish();
    }
}

fn run_translator(
    queue: Queue,
    translator: Translator,
    results: Arc<Mutex<Vec<JobResult>>>,
) {
    loop {
        let job = {
            let (lock, ready) = &*queue;
            let mut pending = lock.lock().unwrap_or_else(|error| error.into_inner());
            loop {
                if let Some(job) = pending.next() {
                    break Some(job);
                }
                if pending.closed {
                    break None;
                }
                pending = ready.wait(pending).unwrap_or_else(|error| error.into_inner());
            }
        };
        let Some(job) = job else { return };
        let (target, kind) = match &job.kind {
            JobKind::Line { target, .. } => (target.clone(), Kind::Sentence),
            JobKind::Draft { target, .. } => (target.clone(), Kind::Draft),
        };
        let output =
            translator.translate(&job.text, &job.source, &target, kind, job.shown.as_deref());
        let result = JobResult {
            kind: job.kind,
            text: output,
        };
        if let Ok(mut queue) = results.lock() {
            queue.push(result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_variants_are_one_language() {
        assert!(same_language("zh-CN", "zh-TW"));
        assert!(same_language("zh-CN", "yue"));
        assert!(!same_language("zh-CN", "en"));
        assert_eq!(joiner("zh-CN"), "");
        assert_eq!(joiner("en"), " ");
    }

    #[test]
    fn translation_must_be_in_the_target_script() {
        assert!(looks_translated("hello", "你好", "zh-CN"));
        assert!(!looks_translated("hello", "hello", "zh-CN"));
        assert!(!looks_translated("hello", "", "zh-CN"));
        assert!(looks_translated("你好", "hello", "en"));
        assert!(!looks_translated("hello", "你好", "en"));
        assert!(looks_translated("hello", "привет", "ru"));
    }

    #[test]
    fn engine_codes_follow_each_service() {
        assert_eq!(
            engine_code("transmart", "zh-CN", true).as_deref(),
            Some("zh")
        );
        assert_eq!(engine_code("transmart", "yue", true), None);
        assert_eq!(
            engine_code("volcengine", "zh-TW", false).as_deref(),
            Some("zh-Hant")
        );
        assert_eq!(engine_code("yandex", "auto", true).as_deref(), Some(""));
        assert_eq!(engine_code("yandex", "auto", false), None);
        assert_eq!(
            engine_code("bing", "zh-CN", false).as_deref(),
            Some("zh-Hans")
        );
        assert_eq!(engine_code("google", "en", true).as_deref(), Some("en"));
    }

    #[test]
    fn same_language_translation_never_calls_network() {
        let translator = Translator::new(AUTO, None);
        assert_eq!(
            translator.translate("你好", "zh-CN", "zh-TW", Kind::Sentence, None),
            Some("你好".to_string())
        );
    }

    #[test]
    fn lines_go_before_drafts_and_only_the_newest_draft_stays() {
        let draft = |text: &str, seq: u64| Job {
            kind: JobKind::Draft {
                seq,
                target: "en".into(),
            },
            text: text.into(),
            source: "zh-CN".into(),
            shown: None,
        };
        let line = |text: &str| Job {
            kind: JobKind::Line {
                line_id: "l1".into(),
                target: "en".into(),
            },
            text: text.into(),
            source: "zh-CN".into(),
            shown: None,
        };

        let mut pending = Pending::default();
        assert!(pending.push(draft("旧草稿", 1)).is_none());
        // 整句进来：排着的草稿被丢回去补「跳过」结果，整句排到最前。
        let dropped = pending.push(line("整句")).expect("过时草稿没被挤掉");
        assert!(matches!(dropped.kind, JobKind::Draft { .. }));
        assert!(pending.push(draft("新草稿", 2)).is_none());

        let first = pending.next().expect("整句应该先翻");
        assert!(matches!(first.kind, JobKind::Line { .. }));
        let second = pending.next().expect("然后是最新的草稿");
        assert_eq!(second.text, "新草稿");
        assert!(pending.next().is_none());
    }

    #[test]
    fn cjk_share_counts_only_letters() {
        let (cjk, letters) = cjk_share("Hello 你好！123");
        assert_eq!(cjk, 2);
        assert_eq!(letters, 7);
    }
}
