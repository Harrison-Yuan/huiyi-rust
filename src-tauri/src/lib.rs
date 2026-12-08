use chrono::{Duration, Utc};
use huiyi_core::ai;
use huiyi_core::audio::AudioFrame;
use huiyi_core::keys::KeyStore;
use huiyi_core::listen::{ListenEngine, SegmentEngine, SpeechSegment};
use huiyi_core::meeting::{MeetingController, MeetingEvent, MeetingOptions, MeetingState};
use huiyi_core::models::{AsrModel, ModelStore};
use huiyi_core::paths::{paths, Paths};
use huiyi_core::providers::{ProviderPreset, PRESETS};
use huiyi_core::session::{
    MeetingNotes, NoteItem, NoteTerm, Session, SessionStore, SessionSummary, TranscriptLine,
};
use huiyi_core::settings::{AiProvider, AppSettings};
use huiyi_core::translate::{AiConfig, Translator};
use huiyi_platform::{
    KeychainStore, MicEvent, MicMonitor, SystemAudioEvent, SystemAudioMonitor, PLATFORM_NAME,
};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub paths: Paths,
    pub settings: Mutex<AppSettings>,
    pub store: Mutex<SessionStore>,
    pub keys: Arc<dyn KeyStore>,
    pub mic: Mutex<Option<MicMonitor>>,
    pub system_audio: Mutex<Option<SystemAudioMonitor>>,
    /// 进行中的会议；空闲时为 None。
    pub meeting: Arc<Mutex<Option<MeetingController>>>,
    /// 只做 VAD 的收听：模型未下载时为 None，只保留电平功能。
    pub speech: Arc<Mutex<Option<SegmentEngine>>>,
}

impl AppState {
    fn new() -> Self {
        let paths = paths().clone();
        if let Err(error) = paths.ensure() {
            eprintln!("无法创建数据目录：{error}");
        }
        let settings = AppSettings::load(&paths.settings_file());
        let store = match SessionStore::open(paths.sessions()) {
            Ok(store) => store,
            Err(error) => {
                huiyi_core::log::debug(format!("store: 打开失败 ({error})"));
                SessionStore::open(std::env::temp_dir().join("huiyi-rust-sessions"))
                    .expect("无法创建临时会议目录")
            }
        };
        huiyi_core::log::debug("app: 启动 huiyi-rust");
        let speech = match SegmentEngine::create(&ModelStore::from_paths()) {
            Ok(engine) => Some(engine),
            Err(error) => {
                huiyi_core::log::debug(format!("vad: 模型未就绪，断句暂不可用 ({error})"));
                None
            }
        };
        Self {
            paths,
            settings: Mutex::new(settings),
            store: Mutex::new(store),
            keys: Arc::new(KeychainStore::new()),
            mic: Mutex::new(None),
            system_audio: Mutex::new(None),
            meeting: Arc::new(Mutex::new(None)),
            speech: Arc::new(Mutex::new(speech)),
        }
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    name: String,
    version: String,
    platform: String,
    data_dir: String,
    models_dir: String,
    sessions_dir: String,
    system_audio: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MicPayload {
    level: Option<f32>,
    error: Option<String>,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemAudioPayload {
    level: Option<f32>,
    error: Option<String>,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SpeechSegmentPayload {
    source: String,
    start: f64,
    end: f64,
    seconds: f64,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PartialPayload {
    source: String,
    text: String,
    lang: String,
    start: f64,
    dst: Option<String>,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeetingStatePayload {
    state: &'static str,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeetingStartedPayload {
    session_id: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeetingEndedPayload {
    session_id: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct NotesReadyPayload {
    session_id: String,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeetingStatus {
    state: &'static str,
    session_id: Option<String>,
    elapsed_seconds: f64,
    mic_enabled: bool,
}

/// 会议进行中时音频进控制器；否则只做 VAD 断句，供设置页的电平测试使用。
fn consume_frame(
    app: &AppHandle,
    meeting: &Arc<Mutex<Option<MeetingController>>>,
    speech: &Arc<Mutex<Option<SegmentEngine>>>,
    frame: &AudioFrame,
) {
    if let Ok(mut guard) = meeting.lock() {
        if let Some(controller) = guard.as_mut() {
            let events = controller.push(frame);
            drop(guard);
            emit_meeting_events(app, events);
            return;
        }
    }
    let Ok(mut guard) = speech.lock() else {
        return;
    };
    let Some(engine) = guard.as_mut() else {
        return;
    };
    for segment in engine.push(frame) {
        emit_segment(app, segment);
    }
}

fn emit_meeting_events(app: &AppHandle, events: Vec<MeetingEvent>) {
    for event in events {
        match event {
            MeetingEvent::Partial {
                source,
                text,
                lang,
                start,
                dst,
            } => {
                let _ = app.emit(
                    "partial",
                    PartialPayload {
                        source: source.id().into(),
                        text,
                        lang,
                        start,
                        dst,
                    },
                );
            }
            MeetingEvent::Line(line) => {
                let _ = app.emit("live-line", line);
            }
            MeetingEvent::State(state) => {
                let _ = app.emit(
                    "meeting-state",
                    MeetingStatePayload { state: state.id() },
                );
            }
        }
    }
}

fn emit_segment(app: &AppHandle, segment: SpeechSegment) {
    let _ = app.emit(
        "speech-segment",
        SpeechSegmentPayload {
            source: segment.source.id().into(),
            start: segment.start,
            end: segment.end,
            seconds: segment.seconds(),
        },
    );
}

#[tauri::command]
fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        name: huiyi_core::APP_NAME.into(),
        version: huiyi_core::VERSION.into(),
        platform: PLATFORM_NAME.into(),
        data_dir: state.paths.roaming.display().to_string(),
        models_dir: state.paths.models().display().to_string(),
        sessions_dir: state.paths.sessions().display().to_string(),
        system_audio: "ScreenCaptureKit · 首次使用需要授权".into(),
    }
}

#[tauri::command]
fn load_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state
        .settings
        .lock()
        .map(|settings| settings.clone())
        .map_err(|_| "设置被占用".to_string())
}

#[tauri::command]
fn save_settings(settings: AppSettings, state: State<'_, AppState>) -> Result<(), String> {
    let file = state.paths.settings_file();
    settings.save(&file).map_err(|error| error.to_string())?;
    *state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())? = settings;
    Ok(())
}

#[tauri::command]
fn list_sessions(state: State<'_, AppState>) -> Result<Vec<SessionSummary>, String> {
    state
        .store
        .lock()
        .map(|store| store.summaries())
        .map_err(|_| "会议库被占用".to_string())
}

#[tauri::command]
fn refresh_sessions(state: State<'_, AppState>) -> Result<Vec<SessionSummary>, String> {
    let mut store = state
        .store
        .lock()
        .map_err(|_| "会议库被占用".to_string())?;
    store.reload().map_err(|error| error.to_string())?;
    Ok(store.summaries())
}

#[tauri::command]
fn get_session(id: String, state: State<'_, AppState>) -> Result<Option<Session>, String> {
    state
        .store
        .lock()
        .map(|store| store.get(&id).cloned())
        .map_err(|_| "会议库被占用".to_string())
}

#[tauri::command]
fn provider_presets() -> Vec<ProviderPreset> {
    PRESETS.to_vec()
}

#[tauri::command]
fn save_provider_key(id: String, key: String, state: State<'_, AppState>) -> Result<(), String> {
    state.keys.save(&id, &key).map_err(|error| error.to_string())
}

#[tauri::command]
fn has_provider_key(id: String, state: State<'_, AppState>) -> Result<bool, String> {
    state
        .keys
        .read(&id)
        .map(|key| key.is_some())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn delete_provider_key(id: String, state: State<'_, AppState>) -> Result<(), String> {
    state.keys.remove(&id).map_err(|error| error.to_string())
}

#[tauri::command]
async fn check_provider(provider: AiProvider, state: State<'_, AppState>) -> Result<(), String> {
    let key = state
        .keys
        .read(&provider.id)
        .map_err(|error| error.to_string())?;
    ai::check_provider(&provider, key.as_deref()).await
}

#[tauri::command]
async fn fetch_models(
    provider: AiProvider,
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
    let key = state
        .keys
        .read(&provider.id)
        .map_err(|error| error.to_string())?;
    ai::list_models(&provider, key.as_deref()).await
}

/// 需要时启动麦克风采集；会议与设置页共用同一个采集器。
fn ensure_mic_monitor(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let mut mic = state.mic.lock().map_err(|_| "麦克风状态被占用".to_string())?;
    if mic.is_some() {
        return Ok(());
    }
    let handle = app.clone();
    let meeting = Arc::clone(&state.meeting);
    let speech = Arc::clone(&state.speech);
    let monitor = MicMonitor::start(move |event| {
        let payload = match event {
            MicEvent::Frame(frame) => {
                consume_frame(&handle, &meeting, &speech, &frame);
                MicPayload {
                    level: Some(frame.level),
                    error: None,
                }
            }
            MicEvent::Error(error) => MicPayload {
                level: None,
                error: Some(error),
            },
        };
        let _ = handle.emit("mic-event", payload);
    })?;
    *mic = Some(monitor);
    Ok(())
}

fn ensure_system_audio_monitor(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let mut monitor = state
        .system_audio
        .lock()
        .map_err(|_| "系统声音状态被占用".to_string())?;
    if monitor.is_some() {
        return Ok(());
    }
    let handle = app.clone();
    let meeting = Arc::clone(&state.meeting);
    let speech = Arc::clone(&state.speech);
    let started = SystemAudioMonitor::start(move |event| {
        let payload = match event {
            SystemAudioEvent::Frame(frame) => {
                consume_frame(&handle, &meeting, &speech, &frame);
                SystemAudioPayload {
                    level: Some(frame.level),
                    error: None,
                }
            }
            SystemAudioEvent::Error(error) => SystemAudioPayload {
                level: None,
                error: Some(error),
            },
        };
        let _ = handle.emit("system-audio-event", payload);
    })?;
    *monitor = Some(started);
    Ok(())
}

fn stop_mic_monitor_now(state: &AppState) {
    if let Ok(mut guard) = state.mic.lock() {
        if let Some(mut monitor) = guard.take() {
            monitor.stop();
        }
    }
}

fn stop_system_audio_now(state: &AppState) {
    if let Ok(mut guard) = state.system_audio.lock() {
        if let Some(mut monitor) = guard.take() {
            monitor.stop();
        }
    }
}

#[tauri::command]
fn start_mic_monitor(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    ensure_mic_monitor(&app, &state)
}

#[tauri::command]
fn stop_mic_monitor(state: State<'_, AppState>) -> Result<(), String> {
    stop_mic_monitor_now(&state);
    Ok(())
}

#[tauri::command]
fn start_system_audio_monitor(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    ensure_system_audio_monitor(&app, &state)
}

#[tauri::command]
fn stop_system_audio_monitor(state: State<'_, AppState>) -> Result<(), String> {
    stop_system_audio_now(&state);
    Ok(())
}

#[tauri::command]
fn start_meeting(app: AppHandle, state: State<'_, AppState>) -> Result<MeetingStatus, String> {
    let mut guard = state
        .meeting
        .lock()
        .map_err(|_| "会议状态被占用".to_string())?;
    if let Some(controller) = guard.as_ref() {
        return Ok(MeetingStatus {
            state: controller.state().id(),
            session_id: Some(controller.id().to_string()),
            elapsed_seconds: controller.elapsed_seconds(),
            mic_enabled: controller.mic_enabled(),
        });
    }

    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?
        .clone();
    let models = ModelStore::from_paths();
    let model = AsrModel::parse(&settings.asr_model);
    if !models.is_ready(model) {
        return Err(format!(
            "{} 的本地模型尚未下载，请先运行 huiyi-cli models 或在设置里下载",
            model.display_name()
        ));
    }
    let language = settings.asr_language.trim();
    let listen = ListenEngine::create(
        &models,
        model,
        4,
        if language.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(language)
        },
    )
    .map_err(|error| error.to_string())?;
    let store = SessionStore::open(state.paths.sessions()).map_err(|error| error.to_string())?;
    let dst_lang = if settings.target.eq_ignore_ascii_case("auto") {
        "zh-CN".to_string()
    } else {
        settings.target.clone()
    };
    let translator = if settings.translation_on {
        let key = settings
            .active_provider()
            .and_then(|provider| state.keys.read(&provider.id).ok().flatten());
        let ai = settings.active_provider().map(|provider| AiConfig {
            provider: provider.clone(),
            key,
        });
        Some(Translator::new(settings.machine_translator.clone(), ai))
    } else {
        None
    };
    let mut controller = MeetingController::start(
        store,
        listen,
        MeetingOptions {
            dst_lang,
            translator,
        },
    )
    .map_err(|error| error.to_string())?;
    controller.set_mic_enabled(settings.listen_mic);
    let status = MeetingStatus {
        state: controller.state().id(),
        session_id: Some(controller.id().to_string()),
        elapsed_seconds: 0.0,
        mic_enabled: controller.mic_enabled(),
    };
    let session_id = controller.id().to_string();
    *guard = Some(controller);
    drop(guard);

    // 开始会议时确保两路采集都在跑；任一失败不结束会议，只是少一路声音。
    if let Err(error) = ensure_mic_monitor(&app, &state) {
        huiyi_core::log::debug(format!("meeting: 麦克风不可用 ({error})"));
    }
    if let Err(error) = ensure_system_audio_monitor(&app, &state) {
        huiyi_core::log::debug(format!("meeting: 系统声音不可用 ({error})"));
    }
    let _ = app.emit("meeting-started", MeetingStartedPayload { session_id });
    let _ = app.emit(
        "meeting-state",
        MeetingStatePayload { state: "listening" },
    );
    Ok(status)
}

#[tauri::command]
fn pause_meeting(
    paused: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<MeetingState, String> {
    let mut guard = state
        .meeting
        .lock()
        .map_err(|_| "会议状态被占用".to_string())?;
    let controller = guard.as_mut().ok_or("当前没有进行中的会议")?;
    let next = controller.set_paused(paused);
    let _ = app.emit("meeting-state", MeetingStatePayload { state: next.id() });
    Ok(next)
}

#[tauri::command]
fn set_meeting_mic(enabled: bool, state: State<'_, AppState>) -> Result<bool, String> {
    let mut guard = state
        .meeting
        .lock()
        .map_err(|_| "会议状态被占用".to_string())?;
    let controller = guard.as_mut().ok_or("当前没有进行中的会议")?;
    controller.set_mic_enabled(enabled);
    Ok(controller.mic_enabled())
}

#[tauri::command]
fn meeting_status(state: State<'_, AppState>) -> Result<MeetingStatus, String> {
    let guard = state
        .meeting
        .lock()
        .map_err(|_| "会议状态被占用".to_string())?;
    Ok(match guard.as_ref() {
        Some(controller) => MeetingStatus {
            state: controller.state().id(),
            session_id: Some(controller.id().to_string()),
            elapsed_seconds: controller.elapsed_seconds(),
            mic_enabled: controller.mic_enabled(),
        },
        None => MeetingStatus {
            state: "idle",
            session_id: None,
            elapsed_seconds: 0.0,
            mic_enabled: true,
        },
    })
}

#[tauri::command]
fn stop_meeting(app: AppHandle, state: State<'_, AppState>) -> Result<Option<String>, String> {
    let mut guard = state
        .meeting
        .lock()
        .map_err(|_| "会议状态被占用".to_string())?;
    let Some(mut controller) = guard.take() else {
        return Ok(None);
    };
    let (saved, events) = controller.stop().map_err(|error| error.to_string())?;
    let finished = controller.session().clone();
    drop(guard);
    emit_meeting_events(&app, events);
    stop_mic_monitor_now(&state);
    stop_system_audio_now(&state);
    if let Ok(mut store) = state.store.lock() {
        let _ = store.reload();
    }
    let _ = app.emit("meeting-state", MeetingStatePayload { state: "idle" });
    if let Some(session_id) = &saved {
        let _ = app.emit(
            "meeting-ended",
            MeetingEndedPayload {
                session_id: session_id.clone(),
            },
        );
        spawn_notes(&app, &state, finished);
    }
    Ok(saved)
}

/// 会议结束、记录落盘后在后台生成纪要；没有 AI 服务或没有逐字稿时跳过。
fn spawn_notes(app: &AppHandle, state: &AppState, session: Session) {
    if session.lines.is_empty() {
        return;
    }
    let settings = match state.settings.lock() {
        Ok(settings) => settings.clone(),
        Err(_) => return,
    };
    let Some(provider) = settings.active_provider().cloned() else {
        return;
    };
    let key = state.keys.read(&provider.id).ok().flatten();
    let config = huiyi_core::notes::NotesConfig { provider, key };
    if !config.usable() {
        return;
    }
    let template_id = settings.default_template_id.clone();
    let language_code = if !settings.notes_language.eq_ignore_ascii_case("auto") {
        settings.notes_language.clone()
    } else if !settings.target.eq_ignore_ascii_case("auto") {
        settings.target.clone()
    } else {
        "zh-CN".to_string()
    };
    let language = huiyi_core::translate::english_name(&language_code).to_string();
    let sessions = state.paths.sessions();
    let handle = app.clone();
    let session_id = session.id.clone();
    let _ = std::thread::Builder::new()
        .name("huiyi-notes".into())
        .spawn(move || {
            let result = huiyi_core::notes::generate(&config, &session.lines, &template_id, &language);
            let notes = match result {
                Ok(notes) => notes,
                Err(error) => {
                    huiyi_core::log::debug(format!("notes: 生成失败 ({error})"));
                    return;
                }
            };
            let mut updated = session;
            updated.notes = Some(notes);
            let store = match SessionStore::open(sessions) {
                Ok(store) => store,
                Err(error) => {
                    huiyi_core::log::debug(format!("notes: 打开会议库失败 ({error})"));
                    return;
                }
            };
            if let Err(error) = store.save(&updated) {
                huiyi_core::log::debug(format!("notes: 保存失败 ({error})"));
                return;
            }
            huiyi_core::log::debug(format!("notes: 已生成 {session_id}"));
            let _ = handle.emit("notes-ready", NotesReadyPayload { session_id });
        });
}

#[tauri::command]
fn open_data_dir(state: State<'_, AppState>) -> Result<(), String> {
    let path = &state.paths.roaming;
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer");
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// 用一条示例会议验证记录读取、纪要展示与界面布局；不影响真实会议。
#[tauri::command]
fn create_demo_session(state: State<'_, AppState>) -> Result<SessionSummary, String> {
    let now = Utc::now();
    let mut session = Session::new(
        Session::new_live_id(now),
        Session::default_title(now),
        now,
    );
    session.ended_at = Some(now + Duration::minutes(32));
    session.has_audio = true;
    session.lines = vec![
        TranscriptLine {
            id: "demo-1".into(),
            t: 3.0,
            speaker: "them".into(),
            src: "Let's align on the launch date before we go deeper.".into(),
            dst: Some("在深入之前，我们先对齐一下发布日期。".into()),
            src_lang: "en".into(),
            dst_lang: "zh-CN".into(),
            voice: Some(0),
            end: Some(7.5),
            ..TranscriptLine::default()
        },
        TranscriptLine {
            id: "demo-2".into(),
            t: 9.0,
            speaker: "me".into(),
            src: "下周三之前完成灰度，周四全量。".into(),
            dst: Some("We can finish the canary before next Wednesday and ship on Thursday.".into()),
            src_lang: "zh-CN".into(),
            dst_lang: "en".into(),
            voice: Some(1),
            end: Some(14.0),
            ..TranscriptLine::default()
        },
        TranscriptLine {
            id: "demo-3".into(),
            t: 18.0,
            speaker: "them".into(),
            src: "The only risk is the migration script.".into(),
            dst: Some("唯一的风险是迁移脚本。".into()),
            src_lang: "en".into(),
            dst_lang: "zh-CN".into(),
            voice: Some(0),
            end: Some(22.0),
            ..TranscriptLine::default()
        },
    ];
    session.notes = Some(MeetingNotes {
        title: Some("发布计划对齐".into()),
        summary: "团队确认下周三前完成灰度，周四全量发布；迁移脚本是当前唯一风险。".into(),
        conclusions: vec![
            NoteItem {
                text: "下周三前完成灰度".into(),
                support: 1,
                t: Some(9.0),
                ..NoteItem::default()
            },
            NoteItem {
                text: "周四全量发布".into(),
                support: 1,
                t: Some(9.0),
                ..NoteItem::default()
            },
        ],
        todos: vec![NoteItem {
            text: "补齐迁移脚本的回滚方案".into(),
            owner: Some("发言人 1".into()),
            due: Some("周二".into()),
            support: 1,
            t: Some(18.0),
            ..NoteItem::default()
        }],
        terms: vec![NoteTerm {
            name: "灰度".into(),
            note: "canary release".into(),
            heard: vec![],
        }],
        ..MeetingNotes::default()
    });

    let mut store = state
        .store
        .lock()
        .map_err(|_| "会议库被占用".to_string())?;
    store.save(&session).map_err(|error| error.to_string())?;
    store.reload().map_err(|error| error.to_string())?;
    Ok(SessionSummary::from(&session))
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn tray_icon() -> tauri::image::Image<'static> {
    let size = 18u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let dx = x as i32 - 9;
            let dy = y as i32 - 8;
            if dx * dx + dy * dy <= 64 {
                let index = ((y * size + x) * 4) as usize;
                rgba[index..index + 4].copy_from_slice(&[0x4F, 0x5B, 0xD5, 0xFF]);
            }
        }
    }
    tauri::image::Image::new_owned(rgba, size, size)
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "打开会译", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    TrayIconBuilder::new()
        .icon(tray_icon())
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// 开发诊断：不打开窗口，直接监听系统声音 3 秒并打印最大电平。
fn probe_system_audio() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let (sender, receiver) = mpsc::channel();
    println!("正在申请系统声音权限并监听 3 秒…");
    match SystemAudioMonitor::start(move |event| {
        if let SystemAudioEvent::Frame(frame) = event {
            let _ = sender.send(frame.level);
        }
    }) {
        Ok(mut monitor) => {
            let started = Instant::now();
            let mut peak = 0.0f32;
            while started.elapsed() < Duration::from_secs(3) {
                if let Ok(level) = receiver.recv_timeout(Duration::from_millis(200)) {
                    peak = peak.max(level);
                }
            }
            monitor.stop();
            println!("系统声音最大电平：{peak:.3}");
        }
        Err(error) => eprintln!("系统声音失败：{error}"),
    }
}

pub fn run() {
    if std::env::args().any(|argument| argument == "--probe-system-audio") {
        probe_system_audio();
        return;
    }
    tauri::Builder::default()
        .setup(|app| {
            app.manage(AppState::new());
            setup_tray(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // 点关闭只是收起窗口；托盘图标还在，会议不会中断。
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            load_settings,
            save_settings,
            list_sessions,
            refresh_sessions,
            get_session,
            provider_presets,
            save_provider_key,
            has_provider_key,
            delete_provider_key,
            check_provider,
            fetch_models,
            start_mic_monitor,
            stop_mic_monitor,
            start_system_audio_monitor,
            stop_system_audio_monitor,
            start_meeting,
            pause_meeting,
            set_meeting_mic,
            meeting_status,
            stop_meeting,
            open_data_dir,
            create_demo_session,
        ])
        .run(tauri::generate_context!())
        .expect("运行会译失败");
}
