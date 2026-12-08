import { invoke } from "@tauri-apps/api/core";
import type {
  AiProvider,
  AppInfo,
  AppSettings,
  ExportResult,
  MeetingState,
  MeetingStatus,
  PlaybackStatus,
  ProviderPreset,
  Session,
  SessionSummary,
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
  meetingStatus: () => invoke<MeetingStatus>("meeting_status"),
  stopMeeting: () => invoke<string | null>("stop_meeting"),
  playSessionLine: (id: string, t: number) =>
    invoke<PlaybackStatus>("play_session_line", { id, t }),
  stopPlayback: () => invoke<void>("stop_playback"),
  playbackStatus: () => invoke<PlaybackStatus>("playback_status"),
  exportSession: (id: string, format: string) =>
    invoke<ExportResult>("export_session", { id, format }),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),
  pickMediaFile: () => invoke<string | null>("pick_media_file"),
  importMedia: (path: string) => invoke<SessionSummary>("import_media", { path }),
};
