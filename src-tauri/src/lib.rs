use chrono::{Duration, Utc};
use huiyi_core::ai;
use huiyi_core::audio::AudioFrame;
use huiyi_core::keys::KeyStore;
use huiyi_core::listen::{ListenEngine, SpeechSegment};
use huiyi_core::models::ModelStore;
use huiyi_core::paths::{paths, Paths};
use huiyi_core::providers::{ProviderPreset, PRESETS};
use huiyi_core::session::{
    MeetingNotes, NoteItem, NoteTerm, Session, SessionStore, SessionSummary, TranscriptLine,
};
use huiyi_core::settings::{AiProvider, AppSettings};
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
    /// 双通道 VAD；模型未下载时为 None，只保留电平功能。
    pub speech: Arc<Mutex<Option<ListenEngine>>>,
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
        let speech = match ListenEngine::create(&ModelStore::from_paths()) {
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

/// 把一帧送进 VAD，并把切好的片段发给界面（识别在下一阶段接上）。
fn consume_frame(app: &AppHandle, speech: &Arc<Mutex<Option<ListenEngine>>>, frame: &AudioFrame) {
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

#[tauri::command]
fn start_mic_monitor(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut mic = state.mic.lock().map_err(|_| "麦克风状态被占用".to_string())?;
    if mic.is_some() {
        return Ok(());
    }
    let handle = app.clone();
    let speech = Arc::clone(&state.speech);
    let monitor = MicMonitor::start(move |event| {
        let payload = match event {
            MicEvent::Frame(frame) => {
                consume_frame(&handle, &speech, &frame);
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

#[tauri::command]
fn stop_mic_monitor(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(mut monitor) = state
        .mic
        .lock()
        .map_err(|_| "麦克风状态被占用".to_string())?
        .take()
    {
        monitor.stop();
    }
    Ok(())
}

#[tauri::command]
fn start_system_audio_monitor(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut monitor = state
        .system_audio
        .lock()
        .map_err(|_| "系统声音状态被占用".to_string())?;
    if monitor.is_some() {
        return Ok(());
    }
    let handle = app.clone();
    let speech = Arc::clone(&state.speech);
    let started = SystemAudioMonitor::start(move |event| {
        let payload = match event {
            SystemAudioEvent::Frame(frame) => {
                consume_frame(&handle, &speech, &frame);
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

#[tauri::command]
fn stop_system_audio_monitor(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(mut monitor) = state
        .system_audio
        .lock()
        .map_err(|_| "系统声音状态被占用".to_string())?
        .take()
    {
        monitor.stop();
    }
    Ok(())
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
            open_data_dir,
            create_demo_session,
        ])
        .run(tauri::generate_context!())
        .expect("运行会译失败");
}
