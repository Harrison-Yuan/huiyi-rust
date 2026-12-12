export type DisplayMode = "Notes" | "Subtitles";
export type SpeakerDisplayMode = "Name" | "NameWithNumber" | "NumberOnly";
export type SpeakKey = "RightCtrl" | "RightAlt" | "RightOption";
/** 线上会议分「电脑 / 麦克风」；线下多人会议只有麦克风，按声音分人。 */
export type MeetingMode = "Online" | "Room";

export interface AppInfo {
  name: string;
  version: string;
  platform: string;
  dataDir: string;
  modelsDir: string;
  sessionsDir: string;
  systemAudio: string;
  /** 系统首选语言，「跟随系统」显示成具体语言用。 */
  systemLanguage: string;
}

/** 数据目录：current 是本次运行用的，configured 是重启后用的。 */
export interface DataDirStatus {
  current: string;
  configured: string;
  default: string;
  custom: boolean;
}

export interface AiProvider {
  id: string;
  preset: string;
  name: string;
  baseUrl: string;
  model: string;
}

export interface ProviderPreset {
  id: string;
  name: string;
  baseUrl: string;
  models: string[];
  keyUrl: string;
  hint: string | null;
  defaultApiPath: string | null;
  keyOptional: boolean;
}

export interface AppSettings {
  providers: AiProvider[];
  activeProviderId: string | null;
  target: string;
  display: DisplayMode;
  uiLanguage: string;
  listenMic: boolean;
  listenMicId: string | null;
  hideFromCaptures: boolean;
  translationOn: boolean;
  machineTranslator: string;
  speakerVoices: boolean;
  redoSpeakers: boolean;
  speakerDisplay: SpeakerDisplayMode;
  speakerNameKeywords: string[] | null;
  meetingMode: MeetingMode;
  liveNotes: boolean;
  glossaryOn: boolean;
  glossaryAiCheck: boolean;
  subtitleFontSize: number;
  overlayOpacity: number;
  defaultTemplateId: string;
  notesLanguage: string;
  speakEnabled: boolean;
  speakKey: SpeakKey;
  speakTarget: string;
  voices: Record<string, string>;
  speakMonitor: boolean;
  speakRouteMic: boolean;
  speakMicId: string | null;
  speakSavedMicId: string | null;
  followMeetingApps: boolean;
  silenceEnd: string;
  silenceMinutes: number;
  launchAtLogin: boolean;
  chinaMirror: boolean;
  asrModel: string;
  asrLanguage: string;
  useRemoteAsr: boolean;
  trayClickStarts: boolean;
  snapshotVisionOn: boolean;
  keepAudio: boolean;
  audioRetentionDays: number;
  meetingDetectPrompt: boolean;
  androidFloatingSubtitles: boolean;
  onboardingDone: boolean;
  [key: string]: unknown;
}

export interface LineFix {
  from: string;
  to: string;
}

export interface TranscriptLine {
  id: string;
  t: number;
  speaker: string;
  src: string;
  dst?: string | null;
  srcLang: string;
  dstLang: string;
  voice?: number | null;
  end?: number | null;
  fixes?: LineFix[] | null;
  starred?: boolean | null;
}

export interface NoteItem {
  text: string;
  owner?: string | null;
  due?: string | null;
  support: number;
  t?: number | null;
  done?: boolean | null;
}

export interface NoteTerm {
  name: string;
  note: string;
  heard: string[];
}

export interface NoteTopic {
  start: number;
  title: string;
  summary: string;
  points: string[];
  pointTimes?: (number | null)[] | null;
}

export interface NoteSection {
  key: string;
  title: string;
  style: string;
  items: NoteItem[];
}

export interface MeetingNotes {
  title?: string | null;
  summary: string;
  topics: NoteTopic[];
  conclusions: NoteItem[];
  todos: NoteItem[];
  terms: NoteTerm[];
  sections?: NoteSection[] | null;
  templateId?: string | null;
  covered: number;
  updatedAt?: string | null;
  final: boolean;
}

export interface Session {
  id: string;
  title: string;
  startedAt: string;
  endedAt?: string | null;
  lines: TranscriptLine[];
  hasAudio: boolean;
  notes?: MeetingNotes | null;
  renamed?: boolean | null;
  templateId?: string | null;
  voiceNames?: Record<string, string> | null;
  voiceGuesses?: Record<string, { name: string; evidence: string }> | null;
  speakerDisplay?: SpeakerDisplayMode | null;
  /** 线下多人会议记 Room；旧记录没有这个字段，按线上理解。 */
  mode?: MeetingMode | null;
  userNotes?: string | null;
  snapshots?: unknown[] | null;
}

export interface SessionSummary {
  id: string;
  title: string;
  displayTitle: string;
  startedAt: string;
  endedAt?: string | null;
  lineCount: number;
  hasNotes: boolean;
  hasAudio: boolean;
  durationSeconds: number;
  starredCount: number;
  groupId?: string | null;
  archived: boolean;
}

export interface SessionGroup {
  id: string;
  name: string;
}

export interface TemplateSection {
  key: string;
  title: string;
  instruction: string;
  owner: boolean;
  due: boolean;
  style: string;
}

export interface NoteTemplate {
  id: string;
  name: string;
  category: string;
  description: string;
  focus: string;
  topics: boolean;
  fishbone: boolean;
  terms: boolean;
  sections: TemplateSection[];
  builtIn: boolean;
}

export interface VoiceInfo {
  voice: number;
  number?: number | null;
  name: string;
  guess?: string | null;
  lines: number;
}

export interface GlossaryTerm {
  term: string;
  aliases: string[];
  misheard: string[];
}

export interface TodoEntry {
  sessionId: string;
  sessionTitle: string;
  startedAt: string;
  index: number;
  text: string;
  owner?: string | null;
  due?: string | null;
  t?: number | null;
  done: boolean;
}

export interface MicPayload {
  level: number | null;
  error: string | null;
}

export type MeetingState = "idle" | "listening" | "paused" | "ending";

export interface MeetingStatus {
  state: MeetingState;
  sessionId?: string | null;
  elapsedSeconds: number;
  micEnabled: boolean;
}

export interface PartialLine {
  source: "mic" | "system";
  text: string;
  lang: string;
  start: number;
  dst?: string | null;
}

export interface MeetingStatePayload {
  state: MeetingState;
}

export interface MeetingStartedPayload {
  sessionId: string;
}

export interface MeetingEndedPayload {
  sessionId: string;
}

export interface NotesReadyPayload {
  sessionId: string;
}

/** 会后整场重新分人完成。 */
export interface RediarizedPayload {
  sessionId: string;
  speakers: number;
}

/** 识别模型在本机的状态。 */
export interface ModelFileStatus {
  id: string;
  name: string;
  ready: boolean;
  verifiedBytes: number;
  totalBytes: number;
}

export interface ModelProgressPayload {
  model: string;
  downloaded: number;
  total: number;
}

/** 会中滚动生成的纪要，实时面板刷新「纪要」标签用。 */
export interface LiveNotesPayload {
  sessionId: string;
  notes: MeetingNotes;
}

export interface PlaybackStatus {
  playing: boolean;
  /** 暂停在中途：此时 playing 为 false，但仍可继续。 */
  paused: boolean;
  positionSeconds: number;
  /** 当前这段音频的总时长；没在播时为 0。 */
  durationSeconds: number;
}

/** 界面上正在播的那一句，以及它的进度。 */
export interface ActivePlayback {
  lineId: string;
  paused: boolean;
  positionSeconds: number;
  durationSeconds: number;
}

export interface ExportResult {
  path: string;
  format: string;
}

export interface AudioDevices {
  input: string[];
  output: string[];
  defaultInput?: string | null;
  virtualMic?: string | null;
}

export interface VirtualMicInfo {
  installed: boolean;
  driverPath?: string | null;
  sha256?: string | null;
  switchTool: boolean;
}

export interface InterpretResult {
  source: string;
  translation?: string | null;
  spoke: boolean;
}

export interface VoiceCloneProvider {
  id: string;
  name: string;
  models: string[];
  defaultBaseUrl: string;
  keyUrl: string;
  needsSampleText: boolean;
}

export interface VoiceCloneSettings {
  enabled: boolean;
  provider: string;
  models: Record<string, string>;
  voiceIds: Record<string, string>;
}

export interface VoiceCloneKeyStatus {
  saved: boolean;
  reusedFromAi: boolean;
}

export interface VoiceSample {
  path: string;
  seconds: number;
}

export interface SyncPreset {
  id: string;
  name: string;
  kind: "WebDav" | "S3";
  defaultEndpoint: string;
  defaultRegion: string;
  defaultPathStyle: boolean;
  helpUrl?: string | null;
}

export interface SyncSettings {
  enabled: boolean;
  preset: string;
  serverUrl: string;
  remoteFolder: string;
  username: string;
  bucket: string;
  region: string;
  pathStyle: boolean;
  autoSync: boolean;
  encryptEnabled: boolean;
  deviceId: string;
}

export interface SyncSecretStatus {
  password: boolean;
  passphrase: boolean;
}

export interface SyncSummary {
  uploadedSessions: number;
  downloadedSessions: number;
  deletedSessions: number;
  updatedMetadata: boolean;
  skippedNotModified: boolean;
}

export interface SyncStatusInfo {
  running: boolean;
  lastSyncAt?: string | null;
  lastSummary?: SyncSummary | null;
  lastFailure?: string | null;
  lastError?: string | null;
}

export interface PairingCode {
  pin: string;
  code: string;
  qrSvg: string;
  hasSync: boolean;
  hasAi: boolean;
}

export interface PairingApplied {
  syncApplied: boolean;
  aiApplied: boolean;
}

export interface UpdateCheck {
  current: string;
  latest: string;
  hasUpdate: boolean;
  notes: string[];
  url: string;
}

export interface SubtitlePayload {
  source: string;
  text: string;
  translation: string | null;
  draft: boolean;
}

export interface SubtitleStyle {
  fontSize: number;
  opacity: number;
}

export interface MeetingApp {
  bundleId: string;
  name: string;
  pid: number;
}

export interface HotkeyPermissions {
  accessibility: boolean;
  inputMonitoring: boolean | null;
  tapAllowed: boolean;
}

export interface HotkeyStatus {
  mode: "tap" | "carbon" | "off";
  combo: string;
  permissions: HotkeyPermissions;
  guidance: string[];
}

export interface MicUser {
  name: string;
  bundleId: string;
  pid: number;
}

export interface MicUsage {
  capturing: boolean;
  users: MicUser[];
  unknown: boolean;
}

export interface MediaPermissionStatus {
  /** authorized / denied / restricted / not-determined / unknown */
  microphone: string;
  screenRecording: boolean;
  guidance: string[];
}

export interface MeetingSnapshot {
  id: string;
  t: number;
  fileName: string;
  caption: string | null;
  createdAt: string;
}

export interface SnapshotCreated {
  sessionId: string;
  snapshot: MeetingSnapshot;
}
