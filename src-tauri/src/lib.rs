use chrono::{Duration, Utc};
use huiyi_core::ai;
use huiyi_core::audio::AudioFrame;
use huiyi_core::export::{self, ExportFormat};
use huiyi_core::glossary::{Glossary, Term};
use huiyi_core::import::{self, ImportOptions};
use huiyi_core::interpret::{self, Speaker};
use huiyi_core::keys::KeyStore;
use huiyi_core::listen::{ListenEngine, SegmentEngine, SpeechSegment};
use huiyi_core::meeting::{MeetingController, MeetingEvent, MeetingOptions, MeetingState};
use huiyi_core::models::{AsrModel, ModelStore};
use huiyi_core::pairing::{self, PairingAiData, PairingPayload, PairingSyncData};
use huiyi_core::paths::{paths, Paths};
use huiyi_core::providers::{ProviderPreset, PRESETS};
use huiyi_core::record;
use huiyi_core::session::{
    MeetingNotes, MeetingSnapshot, NoteItem, NoteTerm, OrgSnapshot, Session, SessionGroup,
    SessionStore, SessionSummary, TranscriptLine,
};
use huiyi_core::settings::{AiProvider, AppSettings, MeetingMode};
use huiyi_core::speakers::{self, VoiceInfo};
use huiyi_core::sync::{self, SyncFailure, SyncSettings, SyncSummary};
use huiyi_core::templates::{NoteTemplate, TemplateStore};
use huiyi_core::translate::{AiConfig, Kind, Translator};
use huiyi_core::updates;
use huiyi_core::voice_clone::{self, VoiceCloneProviderInfo, VoiceCloneSettings};
use huiyi_platform::floating::{self, FloatingOptions};
use huiyi_platform::{
    KeychainStore, MicEvent, MicMonitor, Player, SystemAudioEvent, SystemAudioMonitor,
    PLATFORM_NAME,
};
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// 点句回放用；第一次播放时才打开输出设备。
    pub player: Mutex<Option<Player>>,
    /// 同传译文输出：优先播到虚拟麦克风，让会议软件听到。
    pub ptt_player: Mutex<Option<Player>>,
    /// 按住说话的同传采集；松开或取消后清空。
    pub ptt: Mutex<Option<PttSession>>,
    /// 录制「我的声音」的参考样本；停止后写成 WAV。
    pub voice_sample: Mutex<Option<PttSession>>,
    /// 云同步最近一次结果；界面用它显示状态。
    pub sync_status: Mutex<SyncStatusInfo>,
    /// 正在进行的导入；取消时置位，导入线程在下一个检查点停下。
    pub import_cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// 正在下载的识别模型；取消时置位。
    pub model_download: Mutex<Option<Arc<AtomicBool>>>,
}

/// 一次同步的状态快照。
#[derive(Clone, serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusInfo {
    pub running: bool,
    pub last_sync_at: Option<String>,
    pub last_summary: Option<SyncSummary>,
    pub last_failure: Option<SyncFailure>,
    pub last_error: Option<String>,
}

/// 一次按住说话采集：麦克风监听线程 + 累积的 16 kHz 单声道样本。
pub struct PttSession {
    monitor: MicMonitor,
    buffer: Arc<Mutex<Vec<f32>>>,
}

/// 按住说话最多累积 30 秒，避免按键卡住时无限增长。
const PTT_MAX_SAMPLES: usize = 16_000 * 30;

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
        let sync_status = read_sync_status(&paths.roaming.join("sync-state.json"));
        // 超过保留天数的本地录音在启动时清掉，不阻塞界面。
        let pruned = record::prune(&store, settings.audio_retention_days);
        if pruned > 0 {
            huiyi_core::log::debug(format!("record: 启动时清理了 {pruned} 条过期录音"));
        }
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
            player: Mutex::new(None),
            ptt_player: Mutex::new(None),
            ptt: Mutex::new(None),
            voice_sample: Mutex::new(None),
            sync_status: Mutex::new(sync_status),
            import_cancel: Mutex::new(None),
            model_download: Mutex::new(None),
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
    /// 系统首选语言，界面上把「跟随系统」显示成具体语言。
    system_language: String,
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

/// 会后整场重新分人完成；界面拿它刷新当前会议。
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RediarizedPayload {
    session_id: String,
    speakers: usize,
}

/// 会中滚动生成的纪要，实时面板用它刷新「纪要」标签。
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LiveNotesPayload {
    session_id: String,
    notes: MeetingNotes,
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

/// 悬浮字幕窗要显示的内容：原文 +（可选）译文。
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SubtitlePayload {
    source: String,
    text: String,
    translation: Option<String>,
    /// 正在说的这一句，还没有定稿。
    draft: bool,
}

/// 字幕字号与背景透明度，保存设置后推给字幕窗。
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SubtitleStyle {
    font_size: f64,
    opacity: f64,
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
                let _ = app.emit("subtitle", SubtitlePayload {
                    source: source.id().into(),
                    text: text.clone(),
                    translation: dst.clone(),
                    draft: true,
                });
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
                let _ = app.emit("subtitle", SubtitlePayload {
                    source: line.speaker.clone(),
                    text: line.src.clone(),
                    translation: line.dst.clone(),
                    draft: false,
                });
                let _ = app.emit("live-line", line);
            }
            MeetingEvent::State(state) => {
                let _ = app.emit("meeting-state", MeetingStatePayload { state: state.id() });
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

/// 字幕窗的悬浮属性只能在主线程改；把闭包丢回主线程并等结果。
fn with_subtitle_window<F>(app: &AppHandle, action: F) -> Result<(), String>
where
    F: FnOnce(*mut std::ffi::c_void) -> Result<(), String> + Send + 'static,
{
    let window = app.get_webview_window("subtitle").ok_or("字幕窗口未创建")?;
    let (sender, receiver) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let outcome = match subtitle_handle(&window) {
            Ok(handle) => action(handle),
            Err(error) => Err(error),
        };
        let _ = sender.send(outcome);
    })
    .map_err(|error| error.to_string())?;
    receiver
        .recv_timeout(std::time::Duration::from_secs(3))
        .map_err(|_| "窗口设置超时".to_string())?
}

#[cfg(target_os = "macos")]
fn subtitle_handle(window: &tauri::WebviewWindow) -> Result<*mut std::ffi::c_void, String> {
    window.ns_window().map_err(|error| error.to_string())
}

#[cfg(not(target_os = "macos"))]
fn subtitle_handle(_window: &tauri::WebviewWindow) -> Result<*mut std::ffi::c_void, String> {
    Ok(std::ptr::null_mut())
}

fn configure_subtitle_window(app: &AppHandle, hide_from_captures: bool) -> Result<(), String> {
    with_subtitle_window(app, move |handle| {
        floating::configure(
            handle,
            FloatingOptions {
                hide_from_captures,
                click_through: true,
            },
        )
    })
}

fn set_subtitle_capture_visibility(app: &AppHandle, hidden: bool) -> Result<(), String> {
    with_subtitle_window(app, move |handle| {
        floating::set_hidden_from_captures(handle, hidden)
    })
}

#[tauri::command]
fn subtitle_show(app: AppHandle) -> Result<(), String> {
    let window = app.get_webview_window("subtitle").ok_or("字幕窗口未创建")?;
    window.show().map_err(|error| error.to_string())
}

#[tauri::command]
fn subtitle_hide(app: AppHandle) -> Result<(), String> {
    let window = app.get_webview_window("subtitle").ok_or("字幕窗口未创建")?;
    window.hide().map_err(|error| error.to_string())
}

#[tauri::command]
fn subtitle_visible(app: AppHandle) -> Result<bool, String> {
    let window = app.get_webview_window("subtitle").ok_or("字幕窗口未创建")?;
    window.is_visible().map_err(|error| error.to_string())
}

#[tauri::command]
fn subtitle_style(state: State<'_, AppState>) -> Result<SubtitleStyle, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?;
    Ok(SubtitleStyle {
        font_size: settings.subtitle_font_size,
        opacity: settings.overlay_opacity,
    })
}

/// 切换字幕窗在屏幕共享/录屏里是否可见，同时写回设置。
#[tauri::command]
fn set_hide_from_captures(
    app: AppHandle,
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "设置被占用".to_string())?;
        settings.hide_from_captures = enabled;
        settings
            .save(&state.paths.settings_file())
            .map_err(|error| error.to_string())?;
    }
    set_subtitle_capture_visibility(&app, enabled)
}

/// 登录启动：以系统登录项为准，不用 settings 里的值。
#[tauri::command]
fn launch_at_login_status() -> Result<bool, String> {
    huiyi_platform::login_item::enabled()
}

#[tauri::command]
fn set_launch_at_login(enabled: bool, state: State<'_, AppState>) -> Result<bool, String> {
    huiyi_platform::login_item::set(enabled)?;
    {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "设置被占用".to_string())?;
        settings.launch_at_login = enabled;
        settings
            .save(&state.paths.settings_file())
            .map_err(|error| error.to_string())?;
    }
    huiyi_platform::login_item::enabled()
}

/// 正在运行的会议应用；界面用它提示「要不要开始记录」。
#[tauri::command]
fn meeting_apps() -> Vec<huiyi_platform::MeetingApp> {
    huiyi_platform::running_meeting_apps()
}

/// 全局快捷键的权限与生效方式。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct HotkeyStatus {
    /// `tap` 右 Option · `carbon` 组合键兜底 · `off` 还没生效。
    mode: &'static str,
    /// 当前实际能用的按键说明。
    combo: &'static str,
    permissions: huiyi_platform::HotkeyPermissions,
    guidance: Vec<&'static str>,
}

const TAP_COMBO_LABEL: &str = "右 Option 按住";

/// 快捷键权限状态：设置页用它决定要不要引导用户去授权。
#[cfg(target_os = "macos")]
#[tauri::command]
fn hotkey_status() -> HotkeyStatus {
    use huiyi_platform::hotkey::{HotkeyMode, CARBON_COMBO_LABEL};

    let permissions = huiyi_platform::hotkey_permissions();
    let (mode, combo) = match huiyi_platform::hotkey::active_mode() {
        Some(HotkeyMode::Tap) => ("tap", TAP_COMBO_LABEL),
        Some(HotkeyMode::Carbon) => ("carbon", CARBON_COMBO_LABEL),
        None => ("off", TAP_COMBO_LABEL),
    };
    HotkeyStatus {
        mode,
        combo,
        guidance: huiyi_platform::permission_guidance(&permissions),
        permissions,
    }
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
fn hotkey_status() -> HotkeyStatus {
    let permissions = huiyi_platform::hotkey_permissions();
    HotkeyStatus {
        mode: "off",
        combo: TAP_COMBO_LABEL,
        guidance: huiyi_platform::permission_guidance(&permissions),
        permissions,
    }
}

/// 打开「系统设置 → 隐私与安全性」的指定面板。
#[tauri::command]
fn open_privacy_settings(pane: String) -> Result<(), String> {
    huiyi_platform::open_privacy_pane(&pane)
}

/// 采集权限状态：麦克风与屏幕录制。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MediaPermissionStatus {
    microphone: String,
    screen_recording: bool,
    guidance: Vec<&'static str>,
}

/// 麦克风与屏幕录制的授权情况，只查询不弹框。
#[tauri::command]
fn media_permissions() -> MediaPermissionStatus {
    let permissions = huiyi_platform::media_permissions();
    MediaPermissionStatus {
        guidance: huiyi_platform::media_guidance(&permissions),
        microphone: permissions.microphone,
        screen_recording: permissions.screen_recording,
    }
}

/// 请求屏幕录制授权：系统弹一次框，结果以系统为准（勾选后要重启才生效）。
#[tauri::command]
fn request_screen_permission() -> bool {
    huiyi_platform::request_screen_recording()
}

/// 麦克风占用情况：谁在采集默认输入设备。
#[tauri::command]
fn mic_usage() -> huiyi_platform::MicUsage {
    huiyi_platform::mic_usage()
}

#[tauri::command]
fn app_info(state: State<'_, AppState>) -> AppInfo {
    let system_audio = if cfg!(target_os = "macos") {
        "ScreenCaptureKit · 首次使用需要授权"
    } else if cfg!(target_os = "windows") {
        "WASAPI · Windows 版暂未实现"
    } else {
        "暂不支持"
    };
    AppInfo {
        name: huiyi_core::APP_NAME.into(),
        version: huiyi_core::VERSION.into(),
        platform: PLATFORM_NAME.into(),
        data_dir: state.paths.roaming.display().to_string(),
        models_dir: state.paths.models().display().to_string(),
        sessions_dir: state.paths.sessions().display().to_string(),
        system_audio: system_audio.into(),
        system_language: huiyi_platform::system_language(),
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
fn save_settings(
    app: AppHandle,
    settings: AppSettings,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let file = state.paths.settings_file();
    settings.save(&file).map_err(|error| error.to_string())?;
    let _ = app.emit(
        "subtitle-style",
        SubtitleStyle {
            font_size: settings.subtitle_font_size,
            opacity: settings.overlay_opacity,
        },
    );
    let hide_from_captures = settings.hide_from_captures;
    *state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())? = settings;
    if let Err(error) = set_subtitle_capture_visibility(&app, hide_from_captures) {
        eprintln!("subtitle captures: {error}");
    }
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
    let mut store = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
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
    state
        .keys
        .save(&id, &key)
        .map_err(|error| error.to_string())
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
    let mut mic = state
        .mic
        .lock()
        .map_err(|_| "麦克风状态被占用".to_string())?;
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

/// 麦克风要不要重开：流报错（拔设备时常见），或默认输入换了。
/// 同传打开时默认输入会被切到虚拟麦克风，这不是设备变化，不能跟着重开。
fn mic_should_restart(
    opened: &str,
    current: Option<&str>,
    errored: bool,
    speak_enabled: bool,
) -> bool {
    if errored {
        return true;
    }
    if speak_enabled {
        return false;
    }
    matches!(current, Some(name) if name != opened)
}

/// 麦克风值班线程：拔耳机、切换默认麦克风、蓝牙重连后自动重开采集。
fn spawn_mic_watch(app: AppHandle) {
    let _ = std::thread::Builder::new()
        .name("huiyi-mic-watch".into())
        .spawn(move || {
            let mut delay = 3u64;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(delay));
                delay = 3;
                let Some(state) = app.try_state::<AppState>() else {
                    return;
                };
                let speak_enabled = state
                    .settings
                    .lock()
                    .map(|settings| settings.speak_enabled)
                    .unwrap_or(false);
                let should_restart = {
                    let Ok(guard) = state.mic.lock() else {
                        continue;
                    };
                    let Some(monitor) = guard.as_ref() else {
                        // 没在采集就不用看设备；启动时问系统要麦克风会先弹一次授权框。
                        continue;
                    };
                    mic_should_restart(
                        monitor.device_name(),
                        huiyi_platform::routing::default_input_name().as_deref(),
                        monitor.needs_restart(),
                        speak_enabled,
                    )
                };
                if !should_restart {
                    continue;
                }
                stop_mic_monitor_now(&state);
                match ensure_mic_monitor(&app, &state) {
                    Ok(()) => huiyi_core::log::debug("mic: 设备变化，已重新打开"),
                    Err(error) => {
                        // 设备还没接回来：放慢重试，别每 3 秒弹一次错误。
                        delay = 10;
                        huiyi_core::log::debug(format!("mic: 重新打开失败 ({error})"));
                        let _ = app.emit(
                            "mic-event",
                            MicPayload {
                                level: None,
                                error: Some(format!("麦克风已断开，重新打开失败：{error}")),
                            },
                        );
                    }
                }
            }
        });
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
            "{} 的识别模型还没下载，请在「设置 → 常规 → 本机模型」里点「下载模型」",
            model.display_name()
        ));
    }
    let language = settings.asr_language.trim();
    let listen = ListenEngine::create_with(
        &models,
        model,
        4,
        if language.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(language)
        },
        settings.speaker_voices,
        settings.glossary_on,
    )
    .map_err(|error| error.to_string())?;
    let store = SessionStore::open(state.paths.sessions()).map_err(|error| error.to_string())?;
    let dst_lang = settings.subtitle_language(&huiyi_platform::system_language());
    // 翻译器一直备好：会中在实时面板打开翻译时不用重开会议；关着时不发任何请求。
    let translator = {
        let key = settings
            .active_provider()
            .and_then(|provider| state.keys.read(&provider.id).ok().flatten());
        let ai = settings.active_provider().map(|provider| AiConfig {
            provider: provider.clone(),
            key,
        });
        Some(Translator::new(settings.machine_translator.clone(), ai))
    };
    let mut controller = MeetingController::start(
        store,
        listen,
        MeetingOptions {
            dst_lang,
            translator,
            translate: settings.translation_on,
            keep_audio: settings.keep_audio,
            mode: settings.meeting_mode,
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
    // 线下会议只有麦克风，不去碰屏幕录制，省掉一次注定失败的授权尝试。
    if settings.meeting_mode != MeetingMode::Room {
        if let Err(error) = ensure_system_audio_monitor(&app, &state) {
            huiyi_core::log::debug(format!("meeting: 系统声音不可用 ({error})"));
        }
    }
    let _ = app.emit("meeting-started", MeetingStartedPayload { session_id: session_id.clone() });
    let _ = app.emit("meeting-state", MeetingStatePayload { state: "listening" });
    spawn_live_notes(&app, &state, session_id);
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

/// 会中随时开关字幕翻译；界面同时把选择写进设置，下一场会议沿用。
#[tauri::command]
fn set_meeting_translation(enabled: bool, state: State<'_, AppState>) -> Result<bool, String> {
    let mut guard = state
        .meeting
        .lock()
        .map_err(|_| "会议状态被占用".to_string())?;
    let controller = guard.as_mut().ok_or("当前没有进行中的会议")?;
    controller.set_translation(enabled);
    Ok(controller.translation_enabled())
}

/// 会中改译入语言：只影响之后的新句子，已经写下的译文不动。
#[tauri::command]
fn set_meeting_target(dst_lang: String, state: State<'_, AppState>) -> Result<String, String> {
    let dst_lang = dst_lang.trim().to_string();
    if dst_lang.is_empty() {
        return Err("目标语言不能为空".to_string());
    }
    let mut guard = state
        .meeting
        .lock()
        .map_err(|_| "会议状态被占用".to_string())?;
    let controller = guard.as_mut().ok_or("当前没有进行中的会议")?;
    controller.set_target(dst_lang);
    Ok(controller.target().to_string())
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
        let _ = huiyi_platform::notify::notify(
            "会议已保存",
            &format!("{} · {} 句", finished.display_title(), finished.lines.len()),
        );
        if !spawn_rediarize(&app, &state, finished.clone()) {
            spawn_notes(&app, &state, finished);
            spawn_auto_sync(&app);
        }
    }
    Ok(saved)
}

/// 纪要用的 AI 配置、默认模板和语言；AI 未配置时返回 None。
fn notes_setup(
    state: &AppState,
) -> Option<(huiyi_core::notes::NotesConfig, String, String)> {
    let settings = state.settings.lock().ok()?.clone();
    let provider = settings.active_provider().cloned()?;
    let key = state.keys.read(&provider.id).ok().flatten();
    let config = huiyi_core::notes::NotesConfig { provider, key };
    if !config.usable() {
        return None;
    }
    let language_code = if !settings.notes_language.eq_ignore_ascii_case("auto") {
        settings.notes_language.clone()
    } else {
        settings.subtitle_language(&huiyi_platform::system_language())
    };
    let language = huiyi_core::translate::english_name(&language_code).to_string();
    Some((config, settings.default_template_id.clone(), language))
}

/// 纪要与整场分人都会在会后改同一份 `session.json`；串行写，避免互相覆盖。
static SESSION_WRITE: Mutex<()> = Mutex::new(());

/// 会后整场分人的一次性工作；会议结束时从设置里抓一份快照。
struct RediarizeJob {
    sessions: std::path::PathBuf,
    folder: std::path::PathBuf,
    cache: std::path::PathBuf,
    glossary: Option<std::path::PathBuf>,
    model: AsrModel,
    language: String,
    mirror: bool,
    translate: bool,
    preference: String,
    dst_lang: String,
    ai: Option<AiConfig>,
}

/// 会后整场重新分人：pyannote 分段 + 声纹聚类，把发言人重标一遍，
/// 两个人连着说、VAD 并成一句的在换人处切开重识别。
///
/// 只有保留录音、开着声纹分人、模型就绪的会议才做。接管成功返回 true，此时
/// 纪要与云同步由这个线程收尾——重标过发言人的逐字稿才是纪要该看的版本。
fn spawn_rediarize(app: &AppHandle, state: &AppState, session: Session) -> bool {
    if !session.has_audio {
        return false;
    }
    let settings = match state.settings.lock() {
        Ok(settings) => settings.clone(),
        Err(_) => return false,
    };
    if !settings.speaker_voices {
        return false;
    }
    if !session.lines.iter().any(|line| line.speaker == "them") {
        return false;
    }
    let models = ModelStore::from_paths();
    let model = AsrModel::parse(&settings.asr_model);
    if !models.is_ready(model) || !models.is_speaker_ready() {
        huiyi_core::log::debug("rediarize: 识别或声纹模型未就绪，跳过");
        return false;
    }
    let job = RediarizeJob {
        sessions: state.paths.sessions(),
        folder: state.paths.session_folder(&session.id),
        cache: state.paths.local.join("cache").join("audio"),
        glossary: settings
            .glossary_on
            .then(|| glossary_file(state))
            .filter(|path| path.exists()),
        model,
        language: settings.asr_language.trim().to_string(),
        mirror: settings.china_mirror,
        translate: settings.translation_on,
        preference: settings.machine_translator.clone(),
        dst_lang: settings.subtitle_language(&huiyi_platform::system_language()),
        ai: settings.active_provider().map(|provider| AiConfig {
            provider: provider.clone(),
            key: state.keys.read(&provider.id).ok().flatten(),
        }),
    };
    let handle = app.clone();
    let _ = std::thread::Builder::new()
        .name("huiyi-rediarize".into())
        .spawn(move || {
            let done = rediarize_meeting(&handle, &models, job, session);
            let state = handle.state::<AppState>();
            spawn_notes(&handle, &state, done);
            spawn_auto_sync(&handle);
        });
    true
}

/// 跑整场分人并落盘；任何一步不顺利都返回原样会议，让纪要照常生成。
fn rediarize_meeting(
    app: &AppHandle,
    models: &ModelStore,
    job: RediarizeJob,
    session: Session,
) -> Session {
    if !models.is_diarization_ready() {
        if let Err(error) = models.ensure_diarization(job.mirror, &mut |_, _| {}) {
            huiyi_core::log::debug(format!("rediarize: 分段模型下载失败 ({error})"));
            // 不要让用户以为重分人成功；界面据此提示去「本机模型」重试。
            let _ = app.emit("model-error", "diarization");
            return session;
        }
    }
    let Some(audio) = record::find_audio(&job.folder) else {
        return session;
    };
    let (samples, rate) = match record::audio_pcm(&audio, &job.cache) {
        Ok(pair) => pair,
        Err(error) => {
            huiyi_core::log::debug(format!("rediarize: 读取录音失败 ({error})"));
            return session;
        }
    };
    if rate != huiyi_core::asr::SAMPLE_RATE {
        huiyi_core::log::debug(format!("rediarize: 录音采样率是 {rate} Hz，跳过"));
        return session;
    }
    let hint = if job.language.eq_ignore_ascii_case("auto") {
        None
    } else {
        Some(job.language.as_str())
    };
    let recognizer = match huiyi_core::asr::Recognizer::create(models, job.model, 4, hint) {
        Ok(recognizer) => recognizer,
        Err(error) => {
            huiyi_core::log::debug(format!("rediarize: 识别模型加载失败 ({error})"));
            return session;
        }
    };
    let glossary = job.glossary.as_deref().map(huiyi_core::glossary::Glossary::load);
    let mut recognize = |pcm: &[f32]| {
        let recognized = recognizer.recognize(pcm);
        (recognized.text, recognized.lang)
    };
    let (mut lines, report) = match huiyi_core::rediarize::run(
        models,
        &samples,
        &session.lines,
        glossary.as_ref(),
        &mut recognize,
    ) {
        Ok(result) => result,
        Err(error) => {
            huiyi_core::log::debug(format!("rediarize: 失败 ({error})"));
            return session;
        }
    };
    if report.changed == 0 && report.split == 0 {
        return session;
    }
    // 切开重识别的句子还没有译文；只补新切出来的行，会中失败的旧行不动。
    if job.translate {
        let before: std::collections::HashSet<String> =
            session.lines.iter().map(|line| line.id.clone()).collect();
        let translator = Translator::new(job.preference, job.ai);
        for line in lines.iter_mut() {
            if line.speaker != "them" || before.contains(&line.id) || line.src.trim().is_empty() {
                continue;
            }
            let source = if line.src_lang.trim().is_empty() {
                "auto"
            } else {
                line.src_lang.as_str()
            };
            if huiyi_core::translate::same_language(source, &job.dst_lang) {
                continue;
            }
            if let Some(text) =
                translator.translate(&line.src, source, &job.dst_lang, Kind::Sentence, None)
            {
                line.dst = Some(text);
            }
        }
    }
    let store = match SessionStore::open(job.sessions) {
        Ok(store) => store,
        Err(error) => {
            huiyi_core::log::debug(format!("rediarize: 打开会议库失败 ({error})"));
            return session;
        }
    };
    let speakers = report.speakers;
    let session_id = session.id.clone();
    let _writing = SESSION_WRITE.lock();
    let mut latest = store.get(&session_id).cloned().unwrap_or(session);
    latest.lines = lines;
    let saved = store.save(&latest).map_err(|error| error.to_string());
    drop(_writing);
    if let Err(error) = saved {
        huiyi_core::log::debug(format!("rediarize: 保存失败 ({error})"));
        return latest;
    }
    huiyi_core::log::debug(format!(
        "rediarize: {} 个声音，改号 {} 句，切开 {} 句",
        speakers, report.changed, report.split
    ));
    let _ = app.emit(
        "rediarized",
        RediarizedPayload {
            session_id,
            speakers,
        },
    );
    latest
}

/// 会议结束、记录落盘后在后台生成纪要；没有 AI 服务或没有逐字稿时跳过。
fn spawn_notes(app: &AppHandle, state: &AppState, session: Session) {
    if session.lines.is_empty() {
        return;
    }
    let Some((config, template_id, language)) = notes_setup(state) else {
        return;
    };
    let sessions = state.paths.sessions();
    let handle = app.clone();
    let session_id = session.id.clone();
    let _ = std::thread::Builder::new()
        .name("huiyi-notes".into())
        .spawn(move || {
            let result =
                huiyi_core::notes::generate(&config, &session.lines, &template_id, &language);
            let notes = match result {
                Ok(notes) => notes,
                Err(error) => {
                    huiyi_core::log::debug(format!("notes: 生成失败 ({error})"));
                    return;
                }
            };
            let store = match SessionStore::open(sessions) {
                Ok(store) => store,
                Err(error) => {
                    huiyi_core::log::debug(format!("notes: 打开会议库失败 ({error})"));
                    return;
                }
            };
            let _writing = SESSION_WRITE.lock();
            let mut updated = store.get(&session_id).cloned().unwrap_or(session);
            updated.notes = Some(notes);
            if let Err(error) = store.save(&updated) {
                huiyi_core::log::debug(format!("notes: 保存失败 ({error})"));
                return;
            }
            drop(_writing);
            huiyi_core::log::debug(format!("notes: 已生成 {session_id}"));
            let _ = huiyi_platform::notify::notify("会议纪要已生成", &updated.display_title());
            let _ = handle.emit("notes-ready", NotesReadyPayload { session_id });
        });
}

/// 会中每约 45 秒把新逐字稿并入纪要，通过 `notes-live` 推给实时面板。
/// AI 调用在会议锁之外执行，音频线程照常进帧。
fn spawn_live_notes(app: &AppHandle, state: &AppState, session_id: String) {
    let live = state
        .settings
        .lock()
        .map(|settings| settings.live_notes)
        .unwrap_or(false);
    if !live {
        return;
    }
    let Some((config, template_id, language)) = notes_setup(state) else {
        return;
    };
    let meeting = Arc::clone(&state.meeting);
    let handle = app.clone();
    let _ = std::thread::Builder::new()
        .name("huiyi-live-notes".into())
        .spawn(move || {
            let mut last_attempt = std::time::Instant::now();
            let mut failures = 0u32;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                // 先只取快照，AI 调用期间不占用会议锁。
                let snapshot = {
                    let Ok(guard) = meeting.lock() else {
                        return;
                    };
                    let Some(controller) = guard.as_ref() else {
                        return;
                    };
                    if controller.id() != session_id {
                        return;
                    }
                    if controller.state() == MeetingState::Paused {
                        continue;
                    }
                    let session = controller.session();
                    (session.notes.clone(), session.lines.clone())
                };
                let (previous, lines) = snapshot;
                let covered = previous
                    .as_ref()
                    .map(|notes| notes.covered.max(0) as usize)
                    .unwrap_or(0)
                    .min(lines.len());
                if lines.len() <= covered {
                    continue;
                }
                // 真正的第一版不等 45 秒：有三句或有 20 秒内容就先出一版。
                let first = previous.is_none();
                let due = if first {
                    lines.len() >= 3
                        || last_attempt.elapsed() >= std::time::Duration::from_secs(20)
                } else {
                    // 失败后退避，避免持续打满一个超时的服务。
                    let seconds = if failures == 0 {
                        45
                    } else {
                        (45 * 2u64.pow(failures.min(3))).min(300)
                    };
                    last_attempt.elapsed() >= std::time::Duration::from_secs(seconds)
                };
                if !due {
                    continue;
                }
                last_attempt = std::time::Instant::now();
                match huiyi_core::notes::update_live(
                    &config,
                    &lines,
                    covered,
                    previous.as_ref(),
                    &template_id,
                    &language,
                ) {
                    Ok(notes) => {
                        failures = 0;
                        let Ok(mut guard) = meeting.lock() else {
                            return;
                        };
                        let Some(controller) = guard.as_mut() else {
                            return;
                        };
                        if controller.id() != session_id {
                            return;
                        }
                        controller.set_notes(notes.clone());
                        drop(guard);
                        let _ = handle.emit(
                            "notes-live",
                            LiveNotesPayload {
                                session_id: session_id.clone(),
                                notes,
                            },
                        );
                    }
                    Err(error) => {
                        failures += 1;
                        huiyi_core::log::debug(format!("notes: 实时更新失败 ({error})"));
                    }
                }
            }
        });
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PlaybackStatus {
    playing: bool,
    /// 暂停在中途（区别于播完或没播）。
    paused: bool,
    position_seconds: f64,
    /// 当前这段音频的总时长；没在播时为 0。
    duration_seconds: f64,
}

impl PlaybackStatus {
    fn idle() -> Self {
        Self {
            playing: false,
            paused: false,
            position_seconds: 0.0,
            duration_seconds: 0.0,
        }
    }

    fn of(player: &Player) -> Self {
        Self {
            playing: player.is_playing(),
            paused: player.is_paused(),
            position_seconds: player.position_seconds(),
            duration_seconds: player.duration_seconds(),
        }
    }
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportResult {
    path: String,
    format: String,
}

/// 点逐字稿某一句，从本地录音的对应位置开始播放。
/// m4a 第一次点要整段解码，放后台线程，避免界面卡一下。
#[tauri::command(async)]
fn play_session_line(
    id: String,
    t: f64,
    state: State<'_, AppState>,
) -> Result<PlaybackStatus, String> {
    let folder = state.paths.session_folder(&id);
    let audio = record::find_audio(&folder).ok_or_else(|| "这场会议没有本地录音".to_string())?;
    let cache = state.paths.local.join("cache").join("audio");
    let (samples, rate) = record::audio_pcm(&audio, &cache).map_err(|error| error.to_string())?;
    let mut guard = state
        .player
        .lock()
        .map_err(|_| "播放器被占用".to_string())?;
    if guard.is_none() {
        *guard = Some(Player::open()?);
    }
    let player = guard.as_ref().expect("播放器刚打开");
    player.play(samples, rate, t)?;
    Ok(PlaybackStatus::of(player))
}

/// 暂停播放；`resume_playback` 继续。
#[tauri::command]
fn pause_playback(state: State<'_, AppState>) -> Result<PlaybackStatus, String> {
    let guard = state
        .player
        .lock()
        .map_err(|_| "播放器被占用".to_string())?;
    match guard.as_ref() {
        Some(player) => {
            player.pause();
            Ok(PlaybackStatus::of(player))
        }
        None => Ok(PlaybackStatus::idle()),
    }
}

#[tauri::command]
fn resume_playback(state: State<'_, AppState>) -> Result<PlaybackStatus, String> {
    let guard = state
        .player
        .lock()
        .map_err(|_| "播放器被占用".to_string())?;
    match guard.as_ref() {
        Some(player) => {
            player.resume();
            Ok(PlaybackStatus::of(player))
        }
        None => Ok(PlaybackStatus::idle()),
    }
}

#[tauri::command]
fn stop_playback(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(guard) = state.player.lock() {
        if let Some(player) = guard.as_ref() {
            player.stop();
        }
    }
    Ok(())
}

#[tauri::command]
fn playback_status(state: State<'_, AppState>) -> Result<PlaybackStatus, String> {
    let guard = state
        .player
        .lock()
        .map_err(|_| "播放器被占用".to_string())?;
    Ok(match guard.as_ref() {
        Some(player) => PlaybackStatus::of(player),
        None => PlaybackStatus::idle(),
    })
}

/// 导出到「下载」文件夹，返回最终路径。
#[tauri::command]
fn export_session(
    id: String,
    format: String,
    state: State<'_, AppState>,
) -> Result<ExportResult, String> {
    let format =
        ExportFormat::parse(&format).ok_or_else(|| format!("不支持的导出格式：{format}"))?;
    let guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    let session = guard.get(&id).ok_or_else(|| "找不到这场会议".to_string())?;
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| state.paths.roaming.clone());
    let path = dir.join(format!(
        "{}.{}",
        export::safe_file_name(&session.display_title()),
        format.extension()
    ));
    export::write(session, format, &path).map_err(|error| error.to_string())?;
    Ok(ExportResult {
        path: path.display().to_string(),
        format: format.id().to_string(),
    })
}

/// 在访达里显示刚导出的文件。
#[tauri::command]
fn reveal_path(path: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer");
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    #[cfg(target_os = "macos")]
    command.arg("-R").arg(&path);
    #[cfg(not(target_os = "macos"))]
    {
        let parent = std::path::Path::new(&path)
            .parent()
            .map(|parent| parent.to_path_buf())
            .unwrap_or_else(|| path.clone().into());
        command.arg(parent);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// 用系统文件对话框挑一个音视频文件；取消时返回 None。
#[tauri::command]
fn pick_media_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let script = r#"POSIX path of (choose file with prompt "选择音频或视频" of type {"public.audio", "public.movie"})"#;
        let output = std::process::Command::new("osascript")
            .args(["-e", script])
            .output()
            .map_err(|error| format!("无法打开文件对话框：{error}"))?;
        if !output.status.success() {
            // 用户按了取消。
            return Ok(None);
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok(if path.is_empty() { None } else { Some(path) })
    }
    #[cfg(not(target_os = "macos"))]
    Err("当前平台请把文件拖进窗口导入".into())
}

/// 当前数据目录与默认目录；界面用它展示与「恢复默认」。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DataDirStatus {
    /// 本次运行实际使用的目录。
    current: String,
    /// 重启后会使用的目录（用户改过目录时和 current 不同）。
    configured: String,
    default: String,
    custom: bool,
}

#[tauri::command]
fn data_dir_status() -> DataDirStatus {
    let configured = huiyi_core::paths::configured_data_root()
        .unwrap_or_else(huiyi_core::paths::default_data_root);
    DataDirStatus {
        current: paths().roaming.display().to_string(),
        configured: configured.display().to_string(),
        default: huiyi_core::paths::default_data_root().display().to_string(),
        custom: huiyi_core::paths::configured_data_root().is_some(),
    }
}

/// 用系统对话框挑一个文件夹作为数据目录；取消时返回 None。
#[tauri::command]
fn pick_data_folder() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let script = r#"POSIX path of (choose folder with prompt "选择会译的数据目录")"#;
        let output = std::process::Command::new("osascript")
            .args(["-e", script])
            .output()
            .map_err(|error| format!("无法打开文件夹对话框：{error}"))?;
        if !output.status.success() {
            // 用户按了取消。
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let path = raw.trim_end_matches('/');
        Ok(if path.is_empty() {
            None
        } else {
            Some(path.to_string())
        })
    }
    #[cfg(not(target_os = "macos"))]
    Err("当前平台还不能在应用内选择数据目录".into())
}

/// 切换数据目录：空目录先迁移，已有会译数据的目录直接切换；重启后生效。
#[tauri::command(async)]
fn set_data_dir(path: Option<String>, state: State<'_, AppState>) -> Result<String, String> {
    // 会议或模型下载进行中改目录，容易让一半数据留在旧位置。
    if state
        .meeting
        .lock()
        .map(|guard| guard.is_some())
        .unwrap_or(false)
    {
        return Err("请先结束会议再更改数据目录".into());
    }
    if state
        .model_download
        .lock()
        .map(|guard| guard.is_some())
        .unwrap_or(false)
    {
        return Err("模型下载完成后再更改数据目录".into());
    }

    let current = paths().roaming.clone();
    let Some(text) = path else {
        huiyi_core::paths::set_configured_data_root(None)?;
        return Ok("已恢复默认数据目录，重启会译后生效".into());
    };

    let target = std::path::PathBuf::from(text);
    if target == current {
        return Err("这已经是当前数据目录".into());
    }
    huiyi_core::paths::validate_data_root(&target)?;

    // 目标里已有会译数据（例如切回旧目录）：只改指针，不覆盖。
    if target.join("settings.json").is_file() {
        huiyi_core::paths::set_configured_data_root(Some(&target))?;
        return Ok("已切换到这份已有数据，重启会译后生效".into());
    }
    if dir_has_entries(&target) {
        // 不往用户的其它文件夹里混入会译数据。
        return Err("请选择空文件夹，或一个已有的会译数据目录".into());
    }

    let bytes = huiyi_core::paths::migrate_data(&current, &target)?;
    huiyi_core::paths::set_configured_data_root(Some(&target))?;
    Ok(format!(
        "已复制约 {:.0} MB 到新目录；重启会译后生效，旧目录会保留",
        bytes as f64 / 1_000_000.0
    ))
}

/// 目录里除了 Finder 的 `.DS_Store` 之外还有没有别的东西。
fn dir_has_entries(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| entry.file_name().to_string_lossy() != ".DS_Store")
        })
        .unwrap_or(false)
}

/// 导入音频/视频：解码 → VAD 断句 → 识别 → 写入会议库。可能要跑几十秒，放后台线程。
#[tauri::command(async)]
fn import_media(path: String, state: State<'_, AppState>) -> Result<SessionSummary, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?
        .clone();
    let language = settings.asr_language.trim();
    let options = ImportOptions {
        model: AsrModel::parse(&settings.asr_model),
        threads: 4,
        language: if language.eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(language.to_string())
        },
        keep_audio: true,
        title: None,
        speaker_voices: settings.speaker_voices,
        glossary: settings.glossary_on,
    };
    // 导入可能持续很久，用独立的会议库实例，不占着界面用的那把锁。
    let store = SessionStore::open(state.paths.sessions()).map_err(|error| error.to_string())?;
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = state.import_cancel.lock() {
        *slot = Some(Arc::clone(&cancel));
    }
    let result = import::import_with(
        &store,
        std::path::Path::new(&path),
        &options,
        &mut |_| {},
        &cancel,
    );
    if let Ok(mut slot) = state.import_cancel.lock() {
        *slot = None;
    }
    let session = result.map_err(|error| error.to_string())?;
    huiyi_core::log::debug(format!(
        "import: 完成 {}，{} 句",
        session.id,
        session.lines.len()
    ));
    if let Ok(mut store) = state.store.lock() {
        let _ = store.reload();
    }
    Ok(SessionSummary::from(&session))
}

/// 取消正在进行的导入；导入线程在下一个检查点停下并清掉临时文件。
#[tauri::command]
fn cancel_import(state: State<'_, AppState>) {
    if let Ok(slot) = state.import_cancel.lock() {
        if let Some(flag) = slot.as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

/// 一个识别模型在本机的就绪状态与体积，设置页据此显示「下载」或「已就绪」。
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelFileStatus {
    id: &'static str,
    name: &'static str,
    ready: bool,
    verified_bytes: u64,
    total_bytes: u64,
}

#[tauri::command]
fn model_status() -> Vec<ModelFileStatus> {
    let store = ModelStore::from_paths();
    let mut list: Vec<ModelFileStatus> = AsrModel::ALL
        .iter()
        .map(|model| ModelFileStatus {
            id: model.id(),
            name: model.display_name(),
            ready: store.is_ready(*model),
            verified_bytes: store.verified_bytes_for(*model),
            total_bytes: store.total_bytes_for(*model),
        })
        .collect();
    // 断句、声纹随识别模型下载；分段模型会后按需下载，都在「本机模型」里给出状态。
    for (id, name, files) in [
        ("vad", "Silero VAD（断句）", huiyi_core::models::vad_files()),
        (
            "speaker",
            "CAM++（区分发言人）",
            huiyi_core::models::speaker_files(),
        ),
        (
            "diarization",
            "pyannote（会后整场分人）",
            huiyi_core::models::diarization_files(),
        ),
    ] {
        let total_bytes: u64 = files.iter().map(|file| file.size()).sum();
        let verified_bytes: u64 = files
            .iter()
            .filter(|file| store.file_ready(file))
            .map(|file| file.size())
            .sum();
        list.push(ModelFileStatus {
            id,
            name,
            ready: verified_bytes == total_bytes,
            verified_bytes,
            total_bytes,
        });
    }
    list
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelProgressPayload {
    model: String,
    downloaded: u64,
    total: u64,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelReadyPayload {
    model: String,
}

/// 下载或补齐识别模型；进度经 `model-progress` 推给设置页。
#[tauri::command(async)]
fn download_model(
    app: AppHandle,
    model: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let prefer_mirror = state
        .settings
        .lock()
        .map(|settings| settings.china_mirror)
        .unwrap_or(true);
    let store = ModelStore::from_paths();
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = state.model_download.lock() {
        *slot = Some(Arc::clone(&cancel));
    }
    let handle = app.clone();
    let (id, files) = match model.trim() {
        "vad" => ("vad".to_string(), huiyi_core::models::vad_files()),
        "speaker" => ("speaker".to_string(), huiyi_core::models::speaker_files()),
        "diarization" => (
            "diarization".to_string(),
            huiyi_core::models::diarization_files(),
        ),
        other => {
            let model = AsrModel::parse(other);
            (model.id().to_string(), huiyi_core::models::files_for(model))
        }
    };
    let result = store.ensure_files_with_cancel(
        &files,
        prefer_mirror,
        &mut |downloaded, total| {
            let _ = handle.emit(
                "model-progress",
                ModelProgressPayload {
                    model: id.clone(),
                    downloaded,
                    total,
                },
            );
        },
        &cancel,
    );
    if let Ok(mut slot) = state.model_download.lock() {
        *slot = None;
    }
    result.map_err(|error| error.to_string())?;
    let _ = app.emit("model-ready", ModelReadyPayload { model: id });
    Ok(())
}

/// 取消模型下载；下一个读块检查点停下，留着的 `.part` 会删掉。
#[tauri::command]
fn cancel_model_download(state: State<'_, AppState>) {
    if let Ok(slot) = state.model_download.lock() {
        if let Some(flag) = slot.as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

fn templates_file(state: &AppState) -> TemplateStore {
    TemplateStore::open(state.paths.roaming.join("templates.json"))
}

#[tauri::command]
fn list_templates(state: State<'_, AppState>) -> Vec<NoteTemplate> {
    templates_file(&state).all()
}

/// 新增或更新用户的纪要模板；`id` 为空时由后端生成。
#[tauri::command]
fn save_template(
    template: NoteTemplate,
    state: State<'_, AppState>,
) -> Result<NoteTemplate, String> {
    templates_file(&state)
        .upsert(template)
        .map_err(|error| error.to_string())
}

/// 复制一个模板给自己改；内置模板保持只读。
#[tauri::command]
fn duplicate_template(
    id: String,
    name: String,
    state: State<'_, AppState>,
) -> Result<NoteTemplate, String> {
    let store = templates_file(&state);
    let source = store.find(&id);
    let name = if name.trim().is_empty() {
        format!("{}（我的）", source.name)
    } else {
        name
    };
    store
        .upsert(source.copy_as_mine(&name))
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn delete_template(id: String, state: State<'_, AppState>) -> Result<bool, String> {
    templates_file(&state)
        .remove(&id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn list_groups(state: State<'_, AppState>) -> Result<Vec<SessionGroup>, String> {
    let guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    Ok(guard.groups().to_vec())
}

#[tauri::command]
fn create_group(name: String, state: State<'_, AppState>) -> Result<SessionGroup, String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard.create_group(&name).map_err(|error| error.to_string())
}

#[tauri::command]
fn rename_group(id: String, name: String, state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard
        .rename_group(&id, &name)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn delete_group(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard.delete_group(&id).map_err(|error| error.to_string())
}

#[tauri::command]
fn move_session_group(
    id: String,
    group_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard
        .move_to_group(&id, group_id.as_deref())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn set_session_archived(
    id: String,
    archived: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard
        .set_archived(&id, archived)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn search_sessions(
    query: String,
    state: State<'_, AppState>,
) -> Result<Vec<SessionSummary>, String> {
    let guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    Ok(guard.search(&query))
}

#[tauri::command]
fn toggle_line_star(
    id: String,
    line_id: String,
    state: State<'_, AppState>,
) -> Result<Option<bool>, String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard
        .toggle_line_star(&id, &line_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn rename_speaker(
    id: String,
    voice: i32,
    name: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard
        .rename_speaker(&id, voice, &name)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn session_voices(id: String, state: State<'_, AppState>) -> Result<Vec<VoiceInfo>, String> {
    let guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    let session = guard.get(&id).ok_or_else(|| "找不到这场会议".to_string())?;
    Ok(speakers::voices(session))
}

#[tauri::command]
fn set_session_template(
    id: String,
    template_id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard
        .set_template(&id, &template_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn delete_session(id: String, state: State<'_, AppState>) -> Result<bool, String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    guard.delete_session(&id).map_err(|error| error.to_string())
}

fn glossary_file(state: &AppState) -> std::path::PathBuf {
    huiyi_core::glossary::file_in(&state.paths.roaming)
}

#[tauri::command]
fn list_glossary(state: State<'_, AppState>) -> Vec<Term> {
    Glossary::load(&glossary_file(&state)).terms
}

#[tauri::command]
fn save_glossary_term(term: Term, state: State<'_, AppState>) -> Result<Vec<Term>, String> {
    let path = glossary_file(&state);
    let mut glossary = Glossary::load(&path);
    if !glossary.upsert(term) {
        return Err("术语不能为空".into());
    }
    glossary.save(&path).map_err(|error| error.to_string())?;
    Ok(glossary.terms)
}

#[tauri::command]
fn delete_glossary_term(term: String, state: State<'_, AppState>) -> Result<Vec<Term>, String> {
    let path = glossary_file(&state);
    let mut glossary = Glossary::load(&path);
    glossary.remove(&term);
    glossary.save(&path).map_err(|error| error.to_string())?;
    Ok(glossary.terms)
}

#[tauri::command]
fn list_todos(state: State<'_, AppState>) -> Result<Vec<huiyi_core::todos::TodoEntry>, String> {
    let guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    Ok(huiyi_core::todos::collect(&guard))
}

#[tauri::command]
fn set_todo_done(
    session_id: String,
    index: usize,
    done: bool,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let mut guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    huiyi_core::todos::set_done(&mut guard, &session_id, index, done)
        .map_err(|error| error.to_string())
}

/// 把未完成的待办导出成 `.ics`，写进「下载」文件夹。
#[tauri::command]
fn export_todos(state: State<'_, AppState>) -> Result<ExportResult, String> {
    let guard = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
    let entries = huiyi_core::todos::collect(&guard);
    if entries.iter().all(|entry| entry.done) {
        return Err("没有未完成的待办".into());
    }
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| state.paths.roaming.clone());
    let path = dir.join("会译待办.ics");
    std::fs::write(&path, huiyi_core::todos::ics(&entries))
        .map_err(|error| error.to_string())?;
    Ok(ExportResult {
        path: path.display().to_string(),
        format: "ics".into(),
    })
}

#[tauri::command]
fn list_voices() -> Vec<huiyi_core::tts::Voice> {
    huiyi_core::tts::voices()
}

/// 系统音频设备概况，含虚拟麦克风检测。
#[tauri::command]
fn audio_devices() -> huiyi_platform::routing::Devices {
    huiyi_platform::routing::devices()
}

/// 虚拟麦克风安装情况：驱动路径、SHA-256、能否切换默认输入。
#[tauri::command]
fn virtual_mic_info() -> huiyi_platform::routing::VirtualMicInfo {
    huiyi_platform::routing::virtual_mic_info()
}

/// 切换默认输入设备（需要 SwitchAudioSource）。
#[tauri::command]
fn set_default_input(name: String) -> Result<(), String> {
    huiyi_platform::routing::set_default_input(&name)
}

/// 在浏览器打开 BlackHole 下载页。
#[tauri::command]
fn open_virtual_mic_download() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer");
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(huiyi_platform::routing::BLACKHOLE_DOWNLOAD_URL)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开下载页：{error}"))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct InterpretResult {
    source: String,
    translation: Option<String>,
    spoke: bool,
}

/// 已复刻的云端音色：平台、凭据、模型和音色 id。
struct CloneVoice {
    provider: String,
    credentials: voice_clone::Credentials,
    model: String,
    voice_id: String,
}

/// 「我的声音」开启、填了音色 id、且凭据可用时才返回配置。
fn clone_voice_for(settings: &AppSettings, keys: &dyn KeyStore) -> Option<CloneVoice> {
    let clone = VoiceCloneSettings::from_value(&settings.voice_clone);
    if !clone.enabled {
        return None;
    }
    let provider = voice_clone::find_provider(&clone.provider).id.to_string();
    let voice_id = clone.voice_id_for(&provider)?;
    let credentials =
        voice_clone::resolve_credentials(settings, &provider, |id| keys.read(id).ok().flatten())?;
    Some(CloneVoice {
        model: clone.model_for(&provider),
        provider,
        credentials,
        voice_id,
    })
}

/// 把译文合成成 PCM 并播到指定输出设备；`device` 为虚拟麦克风时会议软件能听到。
struct TtsSpeaker<'a> {
    player: &'a Mutex<Option<Player>>,
    voice: Option<String>,
    device: Option<String>,
    /// 云端复刻音色；合成失败时退回系统声音。
    clone: Option<CloneVoice>,
    language: String,
}

impl Speaker for TtsSpeaker<'_> {
    fn speak(&self, text: &str) -> Result<(), String> {
        let (samples, rate) = match &self.clone {
            Some(clone) => {
                let client = voice_clone::VoiceCloneClient::new();
                match client.synthesize(
                    &clone.provider,
                    &clone.credentials,
                    &clone.model,
                    &clone.voice_id,
                    text,
                    Some(&self.language),
                ) {
                    Ok(pcm) => pcm,
                    Err(error) => {
                        huiyi_core::log::debug(format!(
                            "voice-clone: 合成失败，退回系统声音（{error}）"
                        ));
                        huiyi_core::tts::synth_to_pcm(text, self.voice.as_deref())?
                    }
                }
            }
            None => huiyi_core::tts::synth_to_pcm(text, self.voice.as_deref())?,
        };
        let mut guard = self
            .player
            .lock()
            .map_err(|_| "播放器被占用".to_string())?;
        if guard.is_none() {
            *guard = Some(Player::open_named(self.device.as_deref())?);
        }
        let player = guard.as_ref().expect("播放器刚打开");
        player.play(samples, rate, 0.0)
    }
}

/// 同传模式下默认输入已切到虚拟麦克风，采集要走物理麦克风。
fn capture_input(state: &AppState) -> Option<String> {
    state.settings.lock().ok().and_then(|settings| {
        settings
            .speak_mic_id
            .clone()
            .or_else(|| settings.speak_saved_mic_id.clone())
    })
}

/// 把默认输入切回同传前的设备。
fn restore_saved_input(state: &AppState) -> Result<(), String> {
    let saved = {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "设置被占用".to_string())?;
        let saved = settings.speak_saved_mic_id.take();
        if saved.is_some() {
            settings
                .save(&state.paths.settings_file())
                .map_err(|error| error.to_string())?;
        }
        saved
    };
    if let Some(name) = saved {
        huiyi_platform::routing::set_default_input(&name)?;
    }
    Ok(())
}

/// 打开/关闭同声传译：打开时把默认输入切到虚拟麦克风（会议软件用「默认」即可听到译文），
/// 关闭时切回原来的麦克风。
#[tauri::command]
fn set_speak_enabled(enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    {
        let mut settings = state
            .settings
            .lock()
            .map_err(|_| "设置被占用".to_string())?;
        settings.speak_enabled = enabled;
        settings
            .save(&state.paths.settings_file())
            .map_err(|error| error.to_string())?;
    }
    if !enabled {
        return restore_saved_input(&state);
    }
    let (route, already_saved) = {
        let settings = state
            .settings
            .lock()
            .map_err(|_| "设置被占用".to_string())?;
        (settings.speak_route_mic, settings.speak_saved_mic_id.is_some())
    };
    if !route || already_saved {
        return Ok(());
    }
    let devices = huiyi_platform::routing::devices();
    let Some(virtual_mic) = devices.virtual_mic else {
        return Ok(());
    };
    huiyi_platform::routing::set_default_input(&virtual_mic)?;
    let mut settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?;
    settings.speak_saved_mic_id = devices.default_input;
    settings
        .save(&state.paths.settings_file())
        .map_err(|error| error.to_string())
}

/// 按住说话：开始采集麦克风。
#[tauri::command]
fn ptt_start(state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = state.ptt.lock().map_err(|_| "同传被占用".to_string())?;
    if guard.is_some() {
        return Ok(());
    }
    let buffer = Arc::new(Mutex::new(Vec::<f32>::new()));
    let sink = Arc::clone(&buffer);
    let device = capture_input(&state);
    let monitor = MicMonitor::start_named(device.as_deref(), move |event| {
        if let MicEvent::Frame(frame) = event {
            if let Ok(mut samples) = sink.lock() {
                if samples.len() < PTT_MAX_SAMPLES {
                    let room = PTT_MAX_SAMPLES - samples.len();
                    let take = room.min(frame.samples.len());
                    samples.extend_from_slice(&frame.samples[..take]);
                }
            }
        }
    })?;
    *guard = Some(PttSession { monitor, buffer });
    Ok(())
}

/// 取消这次采集，不朗读。
#[tauri::command]
fn ptt_cancel(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(mut guard) = state.ptt.lock() {
        if let Some(mut session) = guard.take() {
            session.monitor.stop();
        }
    }
    Ok(())
}

/// 松开说话：识别 → 翻译 → 朗读；正在播放时跳过，避免自回声。
#[tauri::command(async)]
fn ptt_release(state: State<'_, AppState>) -> Result<Option<InterpretResult>, String> {
    let session = {
        let mut guard = state.ptt.lock().map_err(|_| "同传被占用".to_string())?;
        guard.take()
    };
    let Some(mut session) = session else {
        return Ok(None);
    };
    session.monitor.stop();
    let samples = {
        let mut buffer = session
            .buffer
            .lock()
            .map_err(|_| "采集缓冲被占用".to_string())?;
        std::mem::take(&mut *buffer)
    };
    if samples.is_empty() {
        return Ok(None);
    }
    if let Ok(guard) = state.player.lock() {
        if guard.as_ref().map(Player::is_playing).unwrap_or(false) {
            return Ok(None);
        }
    }
    if let Ok(guard) = state.ptt_player.lock() {
        if guard.as_ref().map(Player::is_playing).unwrap_or(false) {
            return Ok(None);
        }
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
            "{} 的识别模型还没下载，请在「设置 → 常规 → 本机模型」里点「下载模型」",
            model.display_name()
        ));
    }
    let language = settings.asr_language.trim();
    let recognizer = huiyi_core::asr::Recognizer::create(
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

    // 同传是「我说 → 对方听」：默认译成和我的语言不同的一门常用语言。
    let dst_lang = settings.speak_language(&huiyi_platform::system_language());
    let src_lang = if language.eq_ignore_ascii_case("auto") {
        "auto".to_string()
    } else {
        language.to_string()
    };
    let key = settings
        .active_provider()
        .and_then(|provider| state.keys.read(&provider.id).ok().flatten());
    let ai = settings.active_provider().map(|provider| AiConfig {
        provider: provider.clone(),
        key,
    });
    let translator = Translator::new(settings.machine_translator.clone(), ai);

    let voice =
        huiyi_core::tts::pick_voice(&huiyi_core::tts::voices(), &dst_lang).map(|v| v.name.clone());
    // 装了虚拟麦克风就播过去，让会议软件听到译文；否则退回默认输出。
    let device = huiyi_platform::routing::devices().virtual_mic;
    let speaker = TtsSpeaker {
        player: &state.ptt_player,
        voice,
        device,
        clone: clone_voice_for(&settings, state.keys.as_ref()),
        language: dst_lang.clone(),
    };
    let outcome = interpret::interpret_segment(
        &samples,
        false,
        |buffer| Some(recognizer.recognize(buffer).text),
        |text| translator.translate(text, &src_lang, &dst_lang, Kind::Speak, None),
        &speaker,
    )?;
    Ok(outcome.map(|outcome| InterpretResult {
        source: outcome.source,
        translation: outcome.translation,
        spoke: outcome.spoke,
    }))
}

/// 合成一段文字并播放（试听用）；把 PCM 灌进虚拟麦克风留到后续。
#[tauri::command(async)]
fn speak_text(
    text: String,
    voice: Option<String>,
    state: State<'_, AppState>,
) -> Result<PlaybackStatus, String> {
    let (samples, rate) = huiyi_core::tts::synth_to_pcm(&text, voice.as_deref())?;
    let mut guard = state
        .player
        .lock()
        .map_err(|_| "播放器被占用".to_string())?;
    if guard.is_none() {
        *guard = Some(Player::open()?);
    }
    let player = guard.as_ref().expect("播放器刚打开");
    player.play(samples, rate, 0.0)?;
    Ok(PlaybackStatus::of(player))
}

/// 录制样本最多 60 秒，避免按键卡住时无限增长。
const VOICE_SAMPLE_MAX_SAMPLES: usize = 16_000 * 60;

/// 云端音色克隆平台清单。
#[tauri::command]
fn voice_clone_providers() -> Vec<VoiceCloneProviderInfo> {
    voice_clone::PROVIDERS.to_vec()
}

/// 复刻时默认让用户朗读的参考文本。
#[tauri::command]
fn voice_clone_default_sample_text() -> &'static str {
    voice_clone::DEFAULT_SAMPLE_TEXT
}

#[tauri::command]
fn voice_clone_settings(state: State<'_, AppState>) -> Result<VoiceCloneSettings, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?;
    Ok(VoiceCloneSettings::from_value(&settings.voice_clone))
}

/// 把音色设置写回 `settings.json` 的 `voiceClone` 字段。
fn persist_voice_clone(state: &AppState, clone: &VoiceCloneSettings) -> Result<(), String> {
    let mut settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?;
    settings.voice_clone = clone.to_value();
    settings
        .save(&state.paths.settings_file())
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn save_voice_clone_settings(
    clone: VoiceCloneSettings,
    state: State<'_, AppState>,
) -> Result<(), String> {
    persist_voice_clone(&state, &clone)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VoiceCloneKeyStatus {
    saved: bool,
    reused_from_ai: bool,
}

#[tauri::command]
fn voice_clone_key_status(
    provider: String,
    state: State<'_, AppState>,
) -> Result<VoiceCloneKeyStatus, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?
        .clone();
    let saved = state
        .keys
        .read(&voice_clone::key_id(&provider))
        .ok()
        .flatten()
        .map(|key| !key.trim().is_empty())
        .unwrap_or(false);
    let reused_from_ai =
        voice_clone::resolve_credentials(&settings, &provider, |id| {
            state.keys.read(id).ok().flatten()
        })
        .map(|credentials| credentials.reused_from_ai)
        .unwrap_or(false);
    Ok(VoiceCloneKeyStatus {
        saved,
        reused_from_ai,
    })
}

#[tauri::command]
fn save_voice_clone_key(
    provider: String,
    key: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state
        .keys
        .save(&voice_clone::key_id(&provider), &key)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn delete_voice_clone_key(
    provider: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state
        .keys
        .remove(&voice_clone::key_id(&provider))
        .map_err(|error| error.to_string())
}

/// 开始录制复刻用的参考样本。
#[tauri::command]
fn voice_sample_start(state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = state
        .voice_sample
        .lock()
        .map_err(|_| "录制被占用".to_string())?;
    if guard.is_some() {
        return Ok(());
    }
    let buffer = Arc::new(Mutex::new(Vec::<f32>::new()));
    let sink = Arc::clone(&buffer);
    let device = capture_input(&state);
    let monitor = MicMonitor::start_named(device.as_deref(), move |event| {
        if let MicEvent::Frame(frame) = event {
            if let Ok(mut samples) = sink.lock() {
                if samples.len() < VOICE_SAMPLE_MAX_SAMPLES {
                    let room = VOICE_SAMPLE_MAX_SAMPLES - samples.len();
                    let take = room.min(frame.samples.len());
                    samples.extend_from_slice(&frame.samples[..take]);
                }
            }
        }
    })?;
    *guard = Some(PttSession { monitor, buffer });
    Ok(())
}

#[tauri::command]
fn voice_sample_cancel(state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(mut guard) = state.voice_sample.lock() {
        if let Some(mut session) = guard.take() {
            session.monitor.stop();
        }
    }
    Ok(())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VoiceSample {
    path: String,
    seconds: f64,
}

/// 结束录制并把样本写成 16 kHz WAV，返回路径与秒数。
#[tauri::command(async)]
fn voice_sample_stop(state: State<'_, AppState>) -> Result<Option<VoiceSample>, String> {
    let session = {
        let mut guard = state
            .voice_sample
            .lock()
            .map_err(|_| "录制被占用".to_string())?;
        guard.take()
    };
    let Some(mut session) = session else {
        return Ok(None);
    };
    session.monitor.stop();
    let samples = {
        let mut buffer = session
            .buffer
            .lock()
            .map_err(|_| "采集缓冲被占用".to_string())?;
        std::mem::take(&mut *buffer)
    };
    if samples.len() < 16_000 {
        return Err("录音太短了，请完整朗读三秒以上".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0);
    let path = state
        .paths
        .roaming
        .join("voice-samples")
        .join(format!("sample-{stamp}.wav"));
    let mut writer = record::WavWriter::create(&path).map_err(|error| error.to_string())?;
    writer.write(&samples).map_err(|error| error.to_string())?;
    writer.finish().map_err(|error| error.to_string())?;
    Ok(Some(VoiceSample {
        path: path.display().to_string(),
        seconds: samples.len() as f64 / 16_000.0,
    }))
}

/// 用刚录好的样本在云端复刻音色；成功后写回音色 id 并默认开启「我的声音」。
#[tauri::command(async)]
fn voice_clone_enroll(
    provider: String,
    sample_path: String,
    sample_text: Option<String>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?
        .clone();
    let info = voice_clone::find_provider(&provider);
    let credentials =
        voice_clone::resolve_credentials(&settings, info.id, |id| {
            state.keys.read(id).ok().flatten()
        })
        .ok_or_else(|| format!("{} 还没有可用的 API Key", info.name))?;
    let audio = std::fs::read(&sample_path).map_err(|error| format!("读不到声音样本：{error}"))?;
    let file_name = std::path::Path::new(&sample_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("sample.wav")
        .to_string();
    let mut clone = VoiceCloneSettings::from_value(&settings.voice_clone);
    let model = clone.model_for(info.id);
    let voice_id = voice_clone::VoiceCloneClient::new().enroll(
        info.id,
        &credentials,
        &model,
        &audio,
        &file_name,
        sample_text.as_deref(),
    )?;
    clone.set_voice_id(info.id, Some(&voice_id));
    clone.provider = info.id.to_string();
    clone.enabled = true;
    persist_voice_clone(&state, &clone)?;
    Ok(voice_id)
}

/// 用自己的复刻音色试听一段话（播到默认输出设备）。
#[tauri::command(async)]
fn preview_clone_voice(
    text: Option<String>,
    state: State<'_, AppState>,
) -> Result<PlaybackStatus, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?
        .clone();
    let clone = clone_voice_for(&settings, state.keys.as_ref())
        .ok_or_else(|| "还没有复刻音色，或「我的声音」没开启".to_string())?;
    let text = text.unwrap_or_else(|| voice_clone::DEFAULT_SAMPLE_TEXT.to_string());
    let (samples, rate) = voice_clone::VoiceCloneClient::new().synthesize(
        &clone.provider,
        &clone.credentials,
        &clone.model,
        &clone.voice_id,
        &text,
        None,
    )?;
    let mut guard = state
        .player
        .lock()
        .map_err(|_| "播放器被占用".to_string())?;
    if guard.is_none() {
        *guard = Some(Player::open()?);
    }
    let player = guard.as_ref().expect("播放器刚打开");
    player.play(samples, rate, 0.0)?;
    Ok(PlaybackStatus::of(player))
}

/// 同步需要的本地数据：会议库 + 词库 + 模板 + 分组，直接读写现有文件。
struct AppSync<'a> {
    state: &'a AppState,
}

impl sync::SessionSync for AppSync<'_> {
    fn sessions(&self) -> Vec<Session> {
        let Ok(store) = self.state.store.lock() else {
            return Vec::new();
        };
        store
            .all()
            .iter()
            .filter(|session| session.ended_at.is_some() && !session.lines.is_empty())
            .cloned()
            .collect()
    }

    fn upsert(&self, session: &Session) -> Result<bool, String> {
        let mut store = self
            .state
            .store
            .lock()
            .map_err(|_| "会议库被占用".to_string())?;
        store.save(session).map_err(|error| error.to_string())?;
        store.reload().map_err(|error| error.to_string())?;
        Ok(true)
    }

    fn remove(&self, id: &str) -> Result<bool, String> {
        let mut store = self
            .state
            .store
            .lock()
            .map_err(|_| "会议库被占用".to_string())?;
        store.delete_session(id).map_err(|error| error.to_string())
    }
}

impl sync::MetadataSync for AppSync<'_> {
    fn glossary_terms(&self) -> Vec<Term> {
        Glossary::load(&glossary_file(self.state)).terms
    }

    fn apply_glossary(&self, terms: Vec<Term>) -> Result<(), String> {
        let path = glossary_file(self.state);
        let mut glossary = Glossary::load(&path);
        glossary.terms = terms;
        glossary.save(&path).map_err(|error| error.to_string())
    }

    fn custom_templates(&self) -> Vec<NoteTemplate> {
        templates_file(self.state).mine()
    }

    fn apply_templates(&self, templates: Vec<NoteTemplate>) -> Result<(), String> {
        templates_file(self.state)
            .save_mine(&templates)
            .map_err(|error| error.to_string())
    }

    fn organization(&self) -> (Vec<SessionGroup>, std::collections::BTreeMap<String, OrgSnapshot>) {
        let Ok(store) = self.state.store.lock() else {
            return (Vec::new(), std::collections::BTreeMap::new());
        };
        store.export_organization()
    }

    fn apply_organization(
        &self,
        groups: Vec<SessionGroup>,
        sessions: std::collections::BTreeMap<String, OrgSnapshot>,
    ) -> Result<(), String> {
        let mut store = self
            .state
            .store
            .lock()
            .map_err(|_| "会议库被占用".to_string())?;
        store
            .apply_organization(groups, sessions)
            .map_err(|error| error.to_string())
    }
}

fn read_sync_status(file: &std::path::Path) -> SyncStatusInfo {
    let last_sync_at = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<sync::LocalSyncState>(&text).ok())
        .and_then(|state| state.last_sync_at)
        .map(|at| at.format("%Y-%m-%dT%H:%M:%SZ").to_string());
    SyncStatusInfo {
        last_sync_at,
        ..SyncStatusInfo::default()
    }
}

fn set_sync_running(state: &AppState, running: bool) {
    if let Ok(mut status) = state.sync_status.lock() {
        status.running = running;
    }
}

fn set_sync_status(state: &AppState, result: &Result<SyncSummary, sync::SyncError>) {
    if let Ok(mut status) = state.sync_status.lock() {
        match result {
            Ok(summary) => {
                status.last_sync_at = Some(chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string());
                status.last_summary = Some(summary.clone());
                status.last_failure = None;
                status.last_error = None;
            }
            Err(error) => {
                status.last_failure = Some(error.failure);
                status.last_error = Some(error.message.clone());
            }
        }
    }
}

fn emit_sync_status(app: &AppHandle, state: &AppState) {
    if let Ok(status) = state.sync_status.lock() {
        let _ = app.emit("sync-status", status.clone());
    }
}

/// 用当前设置与密钥跑一次同步。
fn run_sync(state: &AppState) -> Result<SyncSummary, sync::SyncError> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| sync::SyncError::new(SyncFailure::NotConfigured, "设置被占用"))?
        .clone();
    let config = SyncSettings::from_value(&settings.sync);
    let password = state
        .keys
        .read(sync::PASSWORD_KEY_ID)
        .ok()
        .flatten()
        .unwrap_or_default();
    let passphrase = state.keys.read(sync::PASSPHRASE_KEY_ID).ok().flatten();
    let transport = sync::transport_for(&config, &password)
        .map_err(|error| sync::SyncError::new(error.failure, error.message))?;
    let backend = AppSync { state };
    let state_path = state.paths.roaming.join("sync-state.json");
    sync::sync(
        &config,
        &password,
        passphrase.as_deref(),
        transport.as_ref(),
        &backend,
        &backend,
        &state_path,
    )
}

fn perform_sync(app: &AppHandle, state: &AppState) -> Result<SyncSummary, sync::SyncError> {
    set_sync_running(state, true);
    emit_sync_status(app, state);
    let result = run_sync(state);
    set_sync_status(state, &result);
    set_sync_running(state, false);
    emit_sync_status(app, state);
    result
}

/// 会议结束后在后台自动同步一次；没开同步或没开自动同步就跳过。
fn spawn_auto_sync(app: &AppHandle) {
    let enabled = {
        let state = app.state::<AppState>();
        let enabled = match state.settings.lock() {
            Ok(settings) => {
                let config = SyncSettings::from_value(&settings.sync);
                config.enabled && config.auto_sync
            }
            Err(_) => false,
        };
        enabled
    };
    if !enabled {
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let state = handle.state::<AppState>();
        if let Err(error) = perform_sync(&handle, &state) {
            huiyi_core::log::debug(format!("sync: 自动同步失败（{}）", error.message));
        }
    });
}

#[tauri::command]
fn sync_presets() -> Vec<sync::SyncPresetInfo> {
    sync::PRESETS.to_vec()
}

#[tauri::command]
fn load_sync_settings(state: State<'_, AppState>) -> Result<SyncSettings, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?;
    Ok(SyncSettings::from_value(&settings.sync))
}

#[tauri::command]
fn save_sync_settings(
    mut settings: SyncSettings,
    state: State<'_, AppState>,
) -> Result<SyncSettings, String> {
    settings.ensure_device_id();
    let mut app = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?;
    app.sync = settings.to_value();
    app.save(&state.paths.settings_file())
        .map_err(|error| error.to_string())?;
    Ok(settings)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncSecretStatus {
    password: bool,
    passphrase: bool,
}

fn has_secret(state: &AppState, key_id: &str) -> bool {
    state
        .keys
        .read(key_id)
        .ok()
        .flatten()
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
}

#[tauri::command]
fn sync_secret_status(state: State<'_, AppState>) -> Result<SyncSecretStatus, String> {
    Ok(SyncSecretStatus {
        password: has_secret(&state, sync::PASSWORD_KEY_ID),
        passphrase: has_secret(&state, sync::PASSPHRASE_KEY_ID),
    })
}

#[tauri::command]
fn save_sync_secret(kind: String, value: String, state: State<'_, AppState>) -> Result<(), String> {
    let key_id = if kind == "passphrase" {
        sync::PASSPHRASE_KEY_ID
    } else {
        sync::PASSWORD_KEY_ID
    };
    state
        .keys
        .save(key_id, &value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn delete_sync_secret(kind: String, state: State<'_, AppState>) -> Result<(), String> {
    let key_id = if kind == "passphrase" {
        sync::PASSPHRASE_KEY_ID
    } else {
        sync::PASSWORD_KEY_ID
    };
    state
        .keys
        .remove(key_id)
        .map_err(|error| error.to_string())
}

/// 只验证地址、Bucket、密钥与目录可用，不搬运任何数据。
#[tauri::command(async)]
fn test_sync_connection(settings: SyncSettings, state: State<'_, AppState>) -> Result<(), String> {
    let password = state
        .keys
        .read(sync::PASSWORD_KEY_ID)
        .ok()
        .flatten()
        .unwrap_or_default();
    let passphrase = state.keys.read(sync::PASSPHRASE_KEY_ID).ok().flatten();
    settings
        .validate(Some(&password), passphrase.as_deref())
        .map_err(|error| error.to_string())?;
    let transport = sync::transport_for(&settings, &password)
        .map_err(|error| error.message)?;
    transport
        .test_connection()
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn sync_now(app: AppHandle, state: State<'_, AppState>) -> Result<SyncSummary, String> {
    perform_sync(&app, &state).map_err(|error| error.message)
}

#[tauri::command]
fn cloud_sync_status(state: State<'_, AppState>) -> Result<SyncStatusInfo, String> {
    state
        .sync_status
        .lock()
        .map(|status| status.clone())
        .map_err(|_| "同步状态被占用".to_string())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PairingCode {
    pin: String,
    code: String,
    qr_svg: String,
    has_sync: bool,
    has_ai: bool,
}

/// 把当前云同步与 AI 设置（含密钥）打成一个口令保护的配对码。
#[tauri::command]
fn pairing_codes(
    include_sync: bool,
    include_ai: bool,
    pin: Option<String>,
    state: State<'_, AppState>,
) -> Result<PairingCode, String> {
    let settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?
        .clone();
    let mut payload = PairingPayload::default();

    if include_sync {
        let config = SyncSettings::from_value(&settings.sync);
        let password = state
            .keys
            .read(sync::PASSWORD_KEY_ID)
            .ok()
            .flatten()
            .unwrap_or_default();
        if !config.server_url.trim().is_empty()
            && !config.username.trim().is_empty()
            && !password.trim().is_empty()
        {
            let passphrase = if config.encrypt_enabled {
                state.keys.read(sync::PASSPHRASE_KEY_ID).ok().flatten()
            } else {
                None
            };
            payload.sync = Some(PairingSyncData {
                preset: config.preset,
                server_url: config.server_url,
                remote_folder: config.remote_folder,
                username: config.username,
                bucket: config.bucket,
                region: config.region,
                path_style: config.path_style,
                auto_sync: config.auto_sync,
                encrypt_enabled: config.encrypt_enabled,
                password: Some(password),
                passphrase,
            });
        }
    }

    if include_ai {
        if let Some(provider) = settings.active_provider() {
            if !provider.base_url.trim().is_empty() && !provider.model.trim().is_empty() {
                let key = state.keys.read(&provider.id).ok().flatten();
                if provider.info().key_optional || key.is_some() {
                    payload.ai = Some(PairingAiData {
                        preset: provider.preset.clone(),
                        name: provider.name.clone(),
                        base_url: provider.base_url.clone(),
                        model: provider.model.clone(),
                        api_key: key,
                    });
                }
            }
        }
    }

    if payload.is_empty() {
        return Err("没有可导出的配置：先填好云同步或 AI 服务".into());
    }

    let pin = pin
        .map(|value| value.trim().to_string())
        .filter(|value| value.chars().count() >= 4)
        .unwrap_or_else(pairing::generate_pin);
    let code = pairing::encode(&payload, &pin)?;
    let qr_svg = pairing::qr_svg(&code)?;
    Ok(PairingCode {
        pin,
        code,
        qr_svg,
        has_sync: payload.sync.is_some(),
        has_ai: payload.ai.is_some(),
    })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PairingApplied {
    sync_applied: bool,
    ai_applied: bool,
}

/// 导入配对码：写回设置与 Keychain。
#[tauri::command]
fn pairing_import(
    code: String,
    pin: String,
    state: State<'_, AppState>,
) -> Result<PairingApplied, String> {
    let payload = pairing::decode(&code, &pin).ok_or("配对码或口令不正确")?;
    let mut settings = state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())?
        .clone();
    let mut applied = PairingApplied {
        sync_applied: false,
        ai_applied: false,
    };

    if let Some(sync_data) = payload.sync {
        if !sync_data.server_url.trim().is_empty() && !sync_data.username.trim().is_empty() {
            let mut config = SyncSettings::from_value(&settings.sync);
            if !sync_data.preset.trim().is_empty() {
                config.preset = sync_data.preset;
            }
            config.server_url = sync_data.server_url;
            config.remote_folder = sync_data.remote_folder;
            config.username = sync_data.username;
            config.bucket = sync_data.bucket;
            config.region = sync_data.region;
            config.path_style = sync_data.path_style;
            config.auto_sync = sync_data.auto_sync;
            config.encrypt_enabled = sync_data.encrypt_enabled;
            config.enabled = true;
            config.ensure_device_id();
            if let Some(password) = sync_data.password.filter(|value| !value.trim().is_empty()) {
                state
                    .keys
                    .save(sync::PASSWORD_KEY_ID, &password)
                    .map_err(|error| error.to_string())?;
            }
            if sync_data.encrypt_enabled {
                if let Some(passphrase) =
                    sync_data.passphrase.filter(|value| !value.trim().is_empty())
                {
                    state
                        .keys
                        .save(sync::PASSPHRASE_KEY_ID, &passphrase)
                        .map_err(|error| error.to_string())?;
                }
            }
            settings.sync = config.to_value();
            applied.sync_applied = true;
        }
    }

    if let Some(ai_data) = payload.ai {
        if !ai_data.base_url.trim().is_empty() && !ai_data.model.trim().is_empty() {
            let preset = if ai_data.preset.trim().is_empty() {
                "custom".to_string()
            } else {
                ai_data.preset.clone()
            };
            let existing = settings.providers.iter().position(|provider| {
                provider.preset.eq_ignore_ascii_case(&preset)
                    && provider
                        .base_url
                        .trim_end_matches('/')
                        .eq_ignore_ascii_case(ai_data.base_url.trim_end_matches('/'))
                    && provider.model.eq_ignore_ascii_case(&ai_data.model)
            });
            let id = match existing {
                Some(index) => {
                    if !ai_data.name.trim().is_empty() {
                        settings.providers[index].name = ai_data.name.clone();
                    }
                    settings.providers[index].id.clone()
                }
                None => {
                    let mut provider = AiProvider::from_preset(huiyi_core::providers::find_preset(
                        &preset,
                    ));
                    provider.name = if ai_data.name.trim().is_empty() {
                        provider.name.clone()
                    } else {
                        ai_data.name.clone()
                    };
                    provider.base_url = ai_data.base_url.clone();
                    provider.model = ai_data.model.clone();
                    let id = provider.id.clone();
                    settings.providers.push(provider);
                    id
                }
            };
            if let Some(key) = ai_data.api_key.filter(|value| !value.trim().is_empty()) {
                state
                    .keys
                    .save(&id, &key)
                    .map_err(|error| error.to_string())?;
            }
            settings.active_provider_id = Some(id);
            applied.ai_applied = true;
        }
    }

    if !applied.sync_applied && !applied.ai_applied {
        return Err("配对码里没有可用的配置".into());
    }

    settings
        .save(&state.paths.settings_file())
        .map_err(|error| error.to_string())?;
    *state
        .settings
        .lock()
        .map_err(|_| "设置被占用".to_string())? = settings;
    Ok(applied)
}

/// 发版仓库：发布时用 `v0.2.0` 这样的 tag 打正式版。
const UPDATE_REPO: &str = "Harrison-Yuan/meetra";

/// 查最新正式版；只做提示，不在后台下载或替换。
#[tauri::command]
async fn check_updates() -> Result<updates::UpdateCheck, String> {
    tauri::async_runtime::spawn_blocking(|| updates::check(UPDATE_REPO, huiyi_core::VERSION))
        .await
        .map_err(|error| format!("检查更新失败：{error}"))?
}

/// 用系统浏览器打开发布页。
#[tauri::command]
fn open_release_page(url: String) -> Result<(), String> {
    let url = url.trim();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("只能打开发布页链接".into());
    }
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer");
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开浏览器：{error}"))
}

/// 截图插入的结果：属于哪场会议 + 截图本身的元数据。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotCreated {
    session_id: String,
    snapshot: MeetingSnapshot,
}

/// 选区截图插到当前会议；用户按 Esc 取消时返回错误。
#[tauri::command]
fn capture_snapshot(state: State<'_, AppState>) -> Result<SnapshotCreated, String> {
    let (session_id, elapsed) = {
        let mut guard = state
            .meeting
            .lock()
            .map_err(|_| "会议状态被占用".to_string())?;
        let controller = guard.as_mut().ok_or("先开始会议再截图")?;
        (controller.id().to_string(), controller.elapsed_seconds())
    };
    let folder = state
        .store
        .lock()
        .map_err(|_| "会议库被占用".to_string())?
        .folder(&session_id);
    let dir = folder.join("snapshots");
    std::fs::create_dir_all(&dir).map_err(|error| format!("无法创建截图目录：{error}"))?;
    let id = chrono::Utc::now().timestamp_millis().to_string();
    let file_name = format!("snapshots/{id}.png");
    huiyi_platform::snip::capture_interactive(&folder.join(&file_name))?;

    let snapshot = MeetingSnapshot {
        id,
        t: (elapsed * 100.0).round() / 100.0,
        file_name,
        caption: None,
        created_at: Utc::now(),
    };
    {
        let mut guard = state
            .meeting
            .lock()
            .map_err(|_| "会议状态被占用".to_string())?;
        if let Some(controller) = guard.as_mut() {
            controller.add_snapshot(snapshot.clone());
        }
    }
    Ok(SnapshotCreated {
        session_id,
        snapshot,
    })
}

/// 把会议文件夹里的截图读成 data URL，界面直接当图片显示。
#[tauri::command]
fn session_snapshot_data(
    session_id: String,
    file_name: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let folder = state
        .store
        .lock()
        .map_err(|_| "会议库被占用".to_string())?
        .folder(&session_id);
    let bytes = std::fs::read(folder.join(&file_name))
        .map_err(|error| format!("读取截图失败：{error}"))?;
    Ok(format!(
        "data:image/png;base64,{}",
        huiyi_core::codec::base64_encode(&bytes)
    ))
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
    let mut session = Session::new(Session::new_live_id(now), Session::default_title(now), now);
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
            dst: Some(
                "We can finish the canary before next Wednesday and ship on Thursday.".into(),
            ),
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

    let mut store = state.store.lock().map_err(|_| "会议库被占用".to_string())?;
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

fn toggle_subtitle(app: &AppHandle) {
    let Some(window) = app.get_webview_window("subtitle") else {
        return;
    };
    let visible = window.is_visible().unwrap_or(false);
    let _ = if visible { window.hide() } else { window.show() };
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "打开会译", true, None::<&str>)?;
    let subtitles = MenuItem::with_id(app, "subtitles", "显示/隐藏字幕", true, None::<&str>)?;
    let start = MenuItem::with_id(app, "start", "开始会议", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop", "结束会议", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &subtitles, &start, &stop, &quit])?;
    TrayIconBuilder::new()
        .icon(tray_icon())
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "subtitles" => toggle_subtitle(app),
            "start" => {
                let outcome = start_meeting(app.clone(), app.state::<AppState>());
                match outcome {
                    Ok(_) => show_main(app),
                    Err(error) => eprintln!("tray start: {error}"),
                }
            }
            "stop" => {
                if let Err(error) = stop_meeting(app.clone(), app.state::<AppState>()) {
                    eprintln!("tray stop: {error}");
                }
            }
            "quit" => {
                // 退出前把同传切走的默认输入还原。
                if let Some(state) = app.try_state::<AppState>() {
                    if let Err(error) = restore_saved_input(&state) {
                        eprintln!("restore input: {error}");
                    }
                }
                app.exit(0)
            }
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
        // 第二次启动（双击托盘里的应用、命令行再跑一次）只唤起已运行的实例。
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .setup(|app| {
            app.manage(AppState::new());
            setup_tray(app)?;
            spawn_mic_watch(app.handle().clone());
            // 字幕窗默认隐藏，但先把悬浮属性设好，之后 show 就是最终形态。
            let hide_from_captures = app
                .try_state::<AppState>()
                .and_then(|state| {
                    state
                        .settings
                        .lock()
                        .ok()
                        .map(|settings| settings.hide_from_captures)
                })
                .unwrap_or(true);
            if let Err(error) = configure_subtitle_window(app.handle(), hide_from_captures) {
                eprintln!("subtitle: {error}");
            }
            // 全局右 Option：在任意前台应用里按住说话，前端用 ptt_start/ptt_release 响应。
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                match huiyi_platform::hotkey::GlobalHotkey::start(move |event| {
                    let name = match event {
                        huiyi_platform::hotkey::TalkEvent::Press => "press",
                        huiyi_platform::hotkey::TalkEvent::Release => "release",
                    };
                    let _ = handle.emit("ptt-hotkey", name);
                }) {
                    Ok(hotkey) => {
                        eprintln!("hotkey: {:?}", hotkey.mode());
                        // 监听句柄要活到进程结束，不能在这里析构。
                        std::mem::forget(hotkey);
                    }
                    Err(error) => eprintln!("hotkey: {error}"),
                }
            }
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
            set_meeting_translation,
            set_meeting_target,
            meeting_status,
            stop_meeting,
            play_session_line,
            pause_playback,
            resume_playback,
            stop_playback,
            playback_status,
            export_session,
            reveal_path,
            pick_media_file,
            import_media,
            cancel_import,
            data_dir_status,
            pick_data_folder,
            set_data_dir,
            model_status,
            download_model,
            cancel_model_download,
            list_templates,
            save_template,
            duplicate_template,
            delete_template,
            list_groups,
            create_group,
            rename_group,
            delete_group,
            move_session_group,
            set_session_archived,
            search_sessions,
            toggle_line_star,
            rename_speaker,
            session_voices,
            set_session_template,
            delete_session,
            list_glossary,
            save_glossary_term,
            delete_glossary_term,
            list_todos,
            set_todo_done,
            export_todos,
            list_voices,
            audio_devices,
            virtual_mic_info,
            set_default_input,
            open_virtual_mic_download,
            ptt_start,
            ptt_cancel,
            ptt_release,
            set_speak_enabled,
            speak_text,
            voice_clone_providers,
            voice_clone_default_sample_text,
            voice_clone_settings,
            save_voice_clone_settings,
            voice_clone_key_status,
            save_voice_clone_key,
            delete_voice_clone_key,
            voice_sample_start,
            voice_sample_cancel,
            voice_sample_stop,
            voice_clone_enroll,
            preview_clone_voice,
            sync_presets,
            load_sync_settings,
            save_sync_settings,
            sync_secret_status,
            save_sync_secret,
            delete_sync_secret,
            test_sync_connection,
            sync_now,
            cloud_sync_status,
            pairing_codes,
            pairing_import,
            check_updates,
            open_release_page,
            subtitle_show,
            subtitle_hide,
            subtitle_visible,
            subtitle_style,
            set_hide_from_captures,
            launch_at_login_status,
            set_launch_at_login,
            meeting_apps,
            hotkey_status,
            open_privacy_settings,
            media_permissions,
            request_screen_permission,
            mic_usage,
            capture_snapshot,
            session_snapshot_data,
            open_data_dir,
            create_demo_session,
        ])
        .run(tauri::generate_context!())
        .expect("运行会译失败");
}

#[cfg(test)]
mod tests {
    use super::mic_should_restart;

    #[test]
    fn mic_restarts_on_error_or_device_change() {
        // 流报错：即便默认设备名没变也要重开。
        assert!(mic_should_restart(
            "MacBook 麦克风",
            Some("MacBook 麦克风"),
            true,
            false
        ));
        // 默认输入换了（拔耳机、手动切换）。
        assert!(mic_should_restart(
            "AirPods",
            Some("MacBook 麦克风"),
            false,
            false
        ));
        // 同传把默认输入切到 BlackHole：不是设备变化。
        assert!(!mic_should_restart(
            "MacBook 麦克风",
            Some("BlackHole 2ch"),
            false,
            true
        ));
        // 没有默认设备时先不动，等流报错或设备回来。
        assert!(!mic_should_restart("MacBook 麦克风", None, false, false));
        assert!(!mic_should_restart(
            "MacBook 麦克风",
            Some("MacBook 麦克风"),
            false,
            false
        ));
    }
}
