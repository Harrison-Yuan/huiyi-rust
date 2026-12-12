import { invoke } from "@tauri-apps/api/core";
import type {
  AiProvider,
  AppInfo,
  AppSettings,
  AudioDevices,
  DataDirStatus,
  ExportResult,
  GlossaryTerm,
  HotkeyStatus,
  InterpretResult,
  MeetingApp,
  MeetingState,
  MeetingStatus,
  MicUsage,
  MediaPermissionStatus,
  ModelFileStatus,
  NoteTemplate,
  PairingApplied,
  PairingCode,
  PlaybackStatus,
  ProviderPreset,
  Session,
  SessionGroup,
  SessionSummary,
  SnapshotCreated,
  SubtitleStyle,
  TodoEntry,
  VirtualMicInfo,
  VoiceCloneKeyStatus,
  VoiceCloneProvider,
  VoiceCloneSettings,
  VoiceInfo,
  VoiceSample,
  SyncPreset,
  SyncSecretStatus,
  SyncSettings,
  SyncStatusInfo,
  SyncSummary,
  UpdateCheck,
} from "./types";

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  loadSettings: () => invoke<AppSettings>("load_settings"),
  saveSettings: (settings: AppSettings) => invoke<void>("save_settings", { settings }),
  listSessions: () => invoke<SessionSummary[]>("list_sessions"),
  refreshSessions: () => invoke<SessionSummary[]>("refresh_sessions"),
  getSession: (id: string) => invoke<Session | null>("get_session", { id }),
  providerPresets: () => invoke<ProviderPreset[]>("provider_presets"),
  saveProviderKey: (id: string, key: string) =>
    invoke<void>("save_provider_key", { id, key }),
  hasProviderKey: (id: string) => invoke<boolean>("has_provider_key", { id }),
  deleteProviderKey: (id: string) => invoke<void>("delete_provider_key", { id }),
  checkProvider: (provider: AiProvider) => invoke<void>("check_provider", { provider }),
  fetchModels: (provider: AiProvider) => invoke<string[]>("fetch_models", { provider }),
  startMic: () => invoke<void>("start_mic_monitor"),
  stopMic: () => invoke<void>("stop_mic_monitor"),
  startSystemAudio: () => invoke<void>("start_system_audio_monitor"),
  stopSystemAudio: () => invoke<void>("stop_system_audio_monitor"),
  openDataDir: () => invoke<void>("open_data_dir"),
  createDemoSession: () => invoke<SessionSummary>("create_demo_session"),
  startMeeting: () => invoke<MeetingStatus>("start_meeting"),
  pauseMeeting: (paused: boolean) =>
    invoke<MeetingState>("pause_meeting", { paused }),
  setMeetingMic: (enabled: boolean) =>
    invoke<boolean>("set_meeting_mic", { enabled }),
  setMeetingTranslation: (enabled: boolean) =>
    invoke<boolean>("set_meeting_translation", { enabled }),
  setMeetingTarget: (dstLang: string) =>
    invoke<string>("set_meeting_target", { dstLang }),
  meetingStatus: () => invoke<MeetingStatus>("meeting_status"),
  stopMeeting: () => invoke<string | null>("stop_meeting"),
  playSessionLine: (id: string, t: number) =>
    invoke<PlaybackStatus>("play_session_line", { id, t }),
  stopPlayback: () => invoke<void>("stop_playback"),
  pausePlayback: () => invoke<PlaybackStatus>("pause_playback"),
  resumePlayback: () => invoke<PlaybackStatus>("resume_playback"),
  playbackStatus: () => invoke<PlaybackStatus>("playback_status"),
  exportSession: (id: string, format: string) =>
    invoke<ExportResult>("export_session", { id, format }),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),
  pickMediaFile: () => invoke<string | null>("pick_media_file"),
  importMedia: (path: string) => invoke<SessionSummary>("import_media", { path }),
  cancelImport: () => invoke<void>("cancel_import"),
  dataDirStatus: () => invoke<DataDirStatus>("data_dir_status"),
  pickDataFolder: () => invoke<string | null>("pick_data_folder"),
  setDataDir: (path: string | null) => invoke<string>("set_data_dir", { path }),
  modelStatus: () => invoke<ModelFileStatus[]>("model_status"),
  downloadModel: (model: string) => invoke<void>("download_model", { model }),
  cancelModelDownload: () => invoke<void>("cancel_model_download"),
  listTemplates: () => invoke<NoteTemplate[]>("list_templates"),
  saveTemplate: (template: NoteTemplate) =>
    invoke<NoteTemplate>("save_template", { template }),
  duplicateTemplate: (id: string, name: string) =>
    invoke<NoteTemplate>("duplicate_template", { id, name }),
  deleteTemplate: (id: string) => invoke<boolean>("delete_template", { id }),
  listGroups: () => invoke<SessionGroup[]>("list_groups"),
  createGroup: (name: string) => invoke<SessionGroup>("create_group", { name }),
  renameGroup: (id: string, name: string) =>
    invoke<void>("rename_group", { id, name }),
  deleteGroup: (id: string) => invoke<void>("delete_group", { id }),
  moveSessionGroup: (id: string, groupId: string | null) =>
    invoke<void>("move_session_group", { id, groupId }),
  setSessionArchived: (id: string, archived: boolean) =>
    invoke<void>("set_session_archived", { id, archived }),
  searchSessions: (query: string) =>
    invoke<SessionSummary[]>("search_sessions", { query }),
  toggleLineStar: (id: string, lineId: string) =>
    invoke<boolean | null>("toggle_line_star", { id, lineId }),
  renameSpeaker: (id: string, voice: number, name: string) =>
    invoke<void>("rename_speaker", { id, voice, name }),
  sessionVoices: (id: string) => invoke<VoiceInfo[]>("session_voices", { id }),
  setSessionTemplate: (id: string, templateId: string) =>
    invoke<void>("set_session_template", { id, templateId }),
  deleteSession: (id: string) => invoke<boolean>("delete_session", { id }),
  listGlossary: () => invoke<GlossaryTerm[]>("list_glossary"),
  saveGlossaryTerm: (term: GlossaryTerm) =>
    invoke<GlossaryTerm[]>("save_glossary_term", { term }),
  deleteGlossaryTerm: (term: string) =>
    invoke<GlossaryTerm[]>("delete_glossary_term", { term }),
  listTodos: () => invoke<TodoEntry[]>("list_todos"),
  setTodoDone: (sessionId: string, index: number, done: boolean) =>
    invoke<boolean>("set_todo_done", { sessionId, index, done }),
  exportTodos: () => invoke<ExportResult>("export_todos"),
  audioDevices: () => invoke<AudioDevices>("audio_devices"),
  virtualMicInfo: () => invoke<VirtualMicInfo>("virtual_mic_info"),
  setDefaultInput: (name: string) =>
    invoke<void>("set_default_input", { name }),
  openVirtualMicDownload: () => invoke<void>("open_virtual_mic_download"),
  pttStart: () => invoke<void>("ptt_start"),
  pttCancel: () => invoke<void>("ptt_cancel"),
  pttRelease: () => invoke<InterpretResult | null>("ptt_release"),
  setSpeakEnabled: (enabled: boolean) =>
    invoke<void>("set_speak_enabled", { enabled }),
  voiceCloneProviders: () => invoke<VoiceCloneProvider[]>("voice_clone_providers"),
  voiceCloneDefaultSampleText: () =>
    invoke<string>("voice_clone_default_sample_text"),
  voiceCloneSettings: () => invoke<VoiceCloneSettings>("voice_clone_settings"),
  saveVoiceCloneSettings: (clone: VoiceCloneSettings) =>
    invoke<void>("save_voice_clone_settings", { clone }),
  voiceCloneKeyStatus: (provider: string) =>
    invoke<VoiceCloneKeyStatus>("voice_clone_key_status", { provider }),
  saveVoiceCloneKey: (provider: string, key: string) =>
    invoke<void>("save_voice_clone_key", { provider, key }),
  deleteVoiceCloneKey: (provider: string) =>
    invoke<void>("delete_voice_clone_key", { provider }),
  voiceSampleStart: () => invoke<void>("voice_sample_start"),
  voiceSampleCancel: () => invoke<void>("voice_sample_cancel"),
  voiceSampleStop: () => invoke<VoiceSample | null>("voice_sample_stop"),
  voiceCloneEnroll: (
    provider: string,
    samplePath: string,
    sampleText?: string | null
  ) =>
    invoke<string>("voice_clone_enroll", { provider, samplePath, sampleText }),
  previewCloneVoice: (text?: string | null) =>
    invoke<PlaybackStatus>("preview_clone_voice", { text }),
  syncPresets: () => invoke<SyncPreset[]>("sync_presets"),
  loadSyncSettings: () => invoke<SyncSettings>("load_sync_settings"),
  saveSyncSettings: (settings: SyncSettings) =>
    invoke<SyncSettings>("save_sync_settings", { settings }),
  syncSecretStatus: () => invoke<SyncSecretStatus>("sync_secret_status"),
  saveSyncSecret: (kind: string, value: string) =>
    invoke<void>("save_sync_secret", { kind, value }),
  deleteSyncSecret: (kind: string) =>
    invoke<void>("delete_sync_secret", { kind }),
  testSyncConnection: (settings: SyncSettings) =>
    invoke<void>("test_sync_connection", { settings }),
  syncNow: () => invoke<SyncSummary>("sync_now"),
  cloudSyncStatus: () => invoke<SyncStatusInfo>("cloud_sync_status"),
  pairingCodes: (includeSync: boolean, includeAi: boolean, pin?: string | null) =>
    invoke<PairingCode>("pairing_codes", { includeSync, includeAi, pin }),
  pairingImport: (code: string, pin: string) =>
    invoke<PairingApplied>("pairing_import", { code, pin }),
  checkUpdates: () => invoke<UpdateCheck>("check_updates"),
  openReleasePage: (url: string) => invoke<void>("open_release_page", { url }),
  subtitleShow: () => invoke<void>("subtitle_show"),
  subtitleHide: () => invoke<void>("subtitle_hide"),
  subtitleVisible: () => invoke<boolean>("subtitle_visible"),
  subtitleStyle: () => invoke<SubtitleStyle>("subtitle_style"),
  setHideFromCaptures: (enabled: boolean) =>
    invoke<void>("set_hide_from_captures", { enabled }),
  launchAtLoginStatus: () => invoke<boolean>("launch_at_login_status"),
  setLaunchAtLogin: (enabled: boolean) =>
    invoke<boolean>("set_launch_at_login", { enabled }),
  meetingApps: () => invoke<MeetingApp[]>("meeting_apps"),
  hotkeyStatus: () => invoke<HotkeyStatus>("hotkey_status"),
  openPrivacySettings: (pane: string) =>
    invoke<void>("open_privacy_settings", { pane }),
  mediaPermissions: () => invoke<MediaPermissionStatus>("media_permissions"),
  requestScreenPermission: () => invoke<boolean>("request_screen_permission"),
  micUsage: () => invoke<MicUsage>("mic_usage"),
  captureSnapshot: () => invoke<SnapshotCreated>("capture_snapshot"),
  sessionSnapshotData: (sessionId: string, fileName: string) =>
    invoke<string>("session_snapshot_data", { sessionId, fileName }),
};
