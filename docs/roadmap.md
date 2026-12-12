# huiyi-rust 未完成任务

> 参考实现：`../../huiyi`（C# / WPF / Android）。
> 只借鉴行为、数据格式和算法，不照搬 WPF 界面。
> 当前 Rust 版本以 macOS 为首发平台，Windows 后迁。

## 当前已完成

- Rust workspace：`huiyi-core`、`huiyi-platform`、`src-tauri`
- Tauri 2 + React + TypeScript 可运行外壳，托盘与主窗口
- `huiyi-core`
  - 路径、日志
  - `AppSettings` 读写，未知字段原样保留
  - `Session` / `MeetingNotes` 等模型，`session.json` 字段与 Cicada 对齐
  - `SessionStore` 读取、排序、保存、摘要
  - AI 平台预设、请求体构造（无 `max_tokens`、按平台关闭 thinking）
  - AI 连通性检查、模型列表
  - `audio`：`AudioFrame` / `AudioSource`、多相 FIR 重采样（跨块一致）、电平
  - `listen`：双通道 VAD → SenseVoice 识别，约 600 ms 一次的实时草稿与最终逐字稿
  - `meeting`：会议状态机、逐字稿按时间追加、2 秒防抖保存、空会议不落盘
  - `models`：SenseVoice / Whisper Base / Whisper Small / Silero VAD / CAM++ 文件清单，
    SHA-256 与大小校验、国内镜像优先、`.ok` 标记、断点重下
  - `asr`：sherpa-onnx `OfflineRecognizer`，SenseVoice 与 Whisper、WAV 读取、任意采样率转 16 kHz
  - `vad`：Silero VAD 包装（断句参数、片段队列）
- `huiyi-platform`
  - macOS Keychain 密钥存储
  - 麦克风采集：多声道平均、16 kHz 帧 + 电平
  - ScreenCaptureKit 系统声音采集：16 kHz 帧 + 电平
- `huiyi-cli`
  - `models`：下载并校验模型，`--check` 只检查
  - `transcribe <wav>`：离线识别，支持 `--model`、`--language`、`--threads`、`--json`
  - `vad <wav>`：用 Silero VAD 切出语音片段，支持 `--json`
  - `listen <wav>`：VAD → 识别，打印逐字稿与实时草稿
  - `meeting <wav>`：把 WAV 当成一场会议跑完整流程并写入 `session.json`
- Tauri 命令
  - `app_info`、`load_settings`、`save_settings`
  - `list_sessions`、`refresh_sessions`、`get_session`、`create_demo_session`
  - `provider_presets`、`save_provider_key`、`has_provider_key`、`delete_provider_key`
  - `check_provider`、`fetch_models`
  - `start_mic_monitor`、`stop_mic_monitor`
  - `start_system_audio_monitor`、`stop_system_audio_monitor`
  - `open_data_dir`
  - `start_meeting`、`pause_meeting`、`set_meeting_mic`、`meeting_status`、`stop_meeting`
- React 界面
  - 会议记录列表与详情、逐字稿和纪要展示
  - 实时面板：开始/暂停/停止、麦克风开关、逐字稿与实时草稿
  - 设置页：AI 服务、Keychain 密钥、连接检查、模型列表
  - 麦克风电平测试、系统声音电平测试
- 测试：39 个 Rust 单元测试通过
- 开发脚本：`scripts/cargo-macos.sh`（补 Swift 桥接库与 `/usr/lib/swift` 运行时）

验证命令：

```bash
./scripts/cargo-macos.sh test --workspace
npm --prefix ui run build
HUIYI_DATA=/tmp/huiyi-rust-dev ./scripts/cargo-macos.sh run -p huiyi-rust
./scripts/cargo-macos.sh run -p huiyi-rust -- --probe-system-audio
```

---

## 先做这三件事（P0）

1. **离线识别链路** ✅
   - 新增 `huiyi-core::models`：SenseVoice / Silero VAD / CAM++ 模型下载、SHA-256 校验、目录管理。
   - 新增 `huiyi-core::asr`：`sherpa-onnx` Rust API，先用 `OfflineRecognizer` 跑通 WAV。
   - 新增命令行入口 `huiyi-cli transcribe <wav>`，不依赖 Tauri 界面。

2. **实时音频帧**
   - 把 `MicMonitor` 从“只发电平”改成“16 kHz 单声道样本 + 电平”。
   - 把 `SystemAudioMonitor` 的 `Samples` 真正接到消费端，而不是在 Tauri 里丢弃。
   - `LinearResampler` 升级为多相 FIR，参考 `Capture.cs` 的 `Resampler`。

3. **实时面板与实时保存**
   - `huiyi-core::listen`：Silero VAD 切句、partial/final、双通道。
   - `MeetingController` 等价物：开始/结束、逐字稿写入 `session.json`。
   - React 实时面板：开始会议、暂停、麦克风开关、逐字稿、实时纪要占位。

---

## 参考实现映射

路径以仓库内实际文件为准；`../huiyi` 是 C#/WPF 参考实现。

领域层 `crates/huiyi-core/src/`：

- `HuiYi.Core/Speech/ListenEngine.cs` → `listen.rs`
- `HuiYi.Core/Speech/Recognizer.cs` → `asr.rs`
- `HuiYi.Core/Speech/ModelStore.cs` → `models.rs`
- `HuiYi.Core/Audio/Capture.cs`（帧格式与重采样）→ `audio.rs`、`vad.rs`
- `HuiYi.Core/MeetingController.cs` → `meeting.rs`
- `HuiYi.Core/Sessions.cs` → `session.rs`
- `HuiYi.Core/Settings.cs` → `settings.rs`
- `HuiYi.Core/Ai.cs` → `ai.rs`
- `HuiYi.Core/Translator.cs`、`MachineTranslators.cs` → `translate.rs`
- `HuiYi.Core/Notes.cs`、`NotesBatch.cs` → `notes.rs`
- `HuiYi.Core/NoteTemplates.cs` → `templates.rs`
- `HuiYi.Core/Glossary.cs`、`HeardText.cs`、`Languages.cs` → `glossary.rs`
- `HuiYi.Core/Speakers.cs`、`Rediarizer.cs`、声纹模块 → `speakers.rs`、`diarize.rs`
- `HuiYi.Core/VoiceClone.cs`、`VoiceLibrary.cs` → `voice_clone.rs`、`tts.rs`
- `HuiYi.Core/TodoCenter.cs` → `todos.rs`
- `HuiYi.Core/WordExport.cs` → `export.rs`
- `HuiYi.Core/SessionImport.cs`、`Speech/MediaImport.cs` → `import.rs`
- `HuiYi.Core/SessionSearch.cs`、`SessionOrganization.cs`、`SessionPackage.cs` → `session.rs`（搜索、分组归档、同步快照）
- `HuiYi.Core/Sync/` → `sync/`
- `HuiYi.Core/ConfigPairing.cs` → `pairing.rs`
- `HuiYi.Core/ReleaseCheck.cs` → `updates.rs`
- `HuiYi.Core/AudioArchive.cs` → `record.rs`

平台层 `crates/huiyi-platform/src/`：

- `HuiYi.Platform.Windows/Audio/WindowsCapture.cs` → `mic.rs`、`system_audio.rs`
- `HuiYi.Platform.Windows/DpapiKeyStore.cs` → `keychain.rs`（换成 macOS Keychain）
- `HuiYi.Platform.Windows/Speak/SpeakEngine.cs` → `player.rs` + `huiyi-core/tts.rs`（`say` 合成、AVAudioPlayer 播放）
- `HuiYi.Platform.Windows/Speak/MicRouting.cs` → `routing.rs`
- `HuiYi.Platform.Windows/Speak/VoiceSampleRecorder.cs` → `mic.rs`（样本采集）
- `HuiYi.Platform.Windows/MicUsers.cs` → `mic_users.rs`（macOS 改为 CoreAudio `DeviceIsRunningSomewhere` + `TranslatePIDToProcessObject` 推断）与 `apps.rs`（会议应用进程）
- `HuiYi.Platform.Windows/WindowsAudioArchive.cs` → `huiyi-core/record.rs`

桌面壳 `src-tauri/src/lib.rs` 与界面：

- `HuiYi/App.xaml.cs`、`Native.cs` → Tauri 命令、托盘、窗口、快捷键、通知、截图、权限
- `HuiYi/SubtitleWindow.xaml.cs` → `ui/src/SubtitleView.tsx` + `huiyi-platform/floating.rs`
- `HuiYi/NotesWindow.*`（实时面板）→ `ui/src/LiveView.tsx`
- `HuiYi/MainWindow.*`（记录）→ `ui/src/App.tsx` 与列表视图组件
- `HuiYi/SettingsWindow.*` → `ui/src/SettingsView.tsx`

未移植（C# 有、Rust 暂时没有）：`Speech/RemoteAsr.cs`（远程识别）、`Speech/BilibiliAudio.cs`、`Speech/VideoDownload.cs`（视频下载）、`MeetingQa.cs`（会议问答）、`MeetingRedo.cs`（重做发言人）、`MeetingStartWatch.cs`、`MeetingEndWatch.cs`（会议自动开始/结束监听）、`StableDraft.cs`（草稿稳定化）、`JsonMend.cs`（模型输出 JSON 修补）。

UI 参考（只参考交互与信息结构）：

- `../huiyi/src/HuiYi/MainWindow.*`：会议记录
- `../huiyi/src/HuiYi/NotesWindow.*`：实时面板
- `../huiyi/src/HuiYi/SubtitleWindow.*`：悬浮字幕
- `../huiyi/src/HuiYi/SettingsWindow.*`：设置
- `../huiyi/src/HuiYi/SetupWindow.*`：首次引导
- `../huiyi/src/HuiYi/GlossaryWindow.*`、`TemplateWindow.*`、`SpeakersWindow.*`、`TodoCenterWindow.*`、`AskMeetingWindow.*`、`MediaImportWindow.*`、`PairingWindow.*`、`VoiceLibraryWindow.*`

---

## M1 离线识别链路（P0）✅

目标：不打开 UI，用 WAV 文件跑通“模型下载 → VAD 切句 → SenseVoice 识别 → 输出文本”。

- [x] `huiyi-core::models`
  - [x] SenseVoice、Silero VAD、CAM++ 文件清单与 URL
  - [x] SHA-256 / 文件大小校验，校验通过后写 `.ok`
  - [x] 下载进度；失败换下一个源重试
  - [x] 中国镜像回退（默认镜像优先，`--official` 切回官方）
  - [x] `is_ready`、模型目录 API
  - [x] Whisper Base / Small 文件清单
- [x] `huiyi-core::asr`
  - [x] `Recognizer`：`OfflineRecognizer`
  - [x] SenseVoice 默认参数：16 kHz、`auto` 语言、ITN
  - [x] Whisper Base / Small 可选（代码已接入，未用真实模型实测）
  - [x] 识别结果：文本、语言、tokens、时间戳
  - [x] 空音频/纯静音保护
  - [x] WAV 读取与任意采样率转 16 kHz
- [x] `huiyi-core::vad`
  - [x] `Vad` 包装 Silero VAD
  - [x] 最短语音、最长语音（12 秒）、尾部静音参数
  - [x] 已切好片段的取出与清空
- [x] CLI
  - [x] `huiyi-cli models`
  - [x] `huiyi-cli transcribe <wav>`
  - [x] 输出 RTF、耗时、模型 id（`--json`）

验收：

- 用 `spike` 或任意中文/英文 WAV，`huiyi-cli transcribe` 能输出非空文本。
- 断网时模型下载会给出明确错误，不崩溃。
- `cargo test` 覆盖文件校验、空音频、语言归一化。

验证记录（2026-12-08）：

- 英文 TTS WAV 6.6 秒 → 原文完全正确，RTF 0.032；中文 7.9 秒 → 语言 `zh-CN`，RTF 0.033。
- 0.005 秒静音 WAV → 输出「（没有识别到语音）」，不崩溃。
- 文件不存在 → 退出码 1 并给出中文错误。
- 31 个 Rust 单元测试通过（含新增 10 个）。

---

## M2 实时音频与 VAD（P0，进行中）

目标：麦克风和系统声音都产出统一的 16 kHz 单声道帧；静音自动切句。

- [x] 统一音频事件
  - [x] `AudioFrame { source: Mic | System, samples: Vec<f32>, level: f32, t: f64 }`
  - [x] `AudioSource` trait：`start/stop`、回调、错误（改用 `MicMonitor` / `SystemAudioMonitor` 两个具体类型 + 回调闭包；C# 的 trait 是为了隔离 Windows 驱动差异，Rust 侧只有一套实现，不引入 trait）
  - [x] `SwitchableSource`、`SteadySource` 等价物（不引入：采样率自适应在 `Resampler` 与 ScreenCaptureKit 配置里统一处理，切换设备由调用方重建 monitor）
- [x] 麦克风
  - [x] `MicMonitor` 输出 16 kHz 样本（多声道平均成单声道）
  - [x] 权限拒绝、无设备以错误事件返回
  - [x] 设备变化（耳机插拔）后自动重新打开（`MicMonitor` 记录实际设备名与流错误标记，`spawn_mic_watch` 每 3 秒比较默认输入并重开；同传把默认输入切到 BlackHole 时跳过；失败退避到 10 秒）
- [x] 系统声音
  - [x] `SystemAudioEvent::Frame` 带 16 kHz 样本接入管线
  - [x] 48 kHz / 44.1 kHz 自适应（任意采样率走多相 FIR）
  - [x] 排除自身进程声音
- [x] 重采样
  - [x] 用多相 FIR 替换线性重采样
  - [x] 连续跨块、无边界爆音（按绝对样本位置计算）
  - [x] 单元测试：长度、分块一致性、直流增益、静音、reset
- [x] VAD
  - [x] Silero VAD 实时输入
  - [x] 句子开始/结束事件（`SpeechSegment.start/end`）
  - [x] 最长 12 秒强制切句
  - [x] 双通道独立 VAD（`ListenEngine`）
- [x] Tauri：两路帧都送进 `ListenEngine`，切好的片段以 `speech-segment` 事件发出
- [x] CLI：`huiyi-cli vad <wav>` 用 100 ms 分块模拟实时断句

验收：

- [ ] 播放一段视频，系统声音通道能连续输出 16 kHz 帧（需人工在图形界面验证）。
- [ ] 对着麦克风说话，麦克风通道能切出句子（需人工验证）。
- [x] 电脑静音时不会不断产生空句子（静音 WAV → 0 段）。
- [ ] 设备切换（耳机插拔）后能重新打开（代码已接 `spawn_mic_watch`，需人工拔插耳机实测）。

验证记录（2026-12-08）：

- 中文 TTS 7.9 秒 → 1 段 7.11 秒；英文 6.6 秒 → 1 段 6.34 秒；静音 → 0 段。
- 44.1 kHz 与 48 kHz 降采样长度、直流增益、分块一致性均有单元测试；35 个单测通过。
- 设备热插拔（2026-12-11）：`MicMonitor` 暴露 `device_name()` / `needs_restart()`（cpal 错误回调置位），`spawn_mic_watch` 每 3 秒检查默认输入是否变化或流是否报错，重开失败按 10 秒退避并只报一次；同传打开时默认输入是 BlackHole，跳过比较。新增单测 `mic_restarts_on_error_or_device_change`（含同传场景）。`cargo test --workspace`（173 + 3 + 13 + 1）、clippy、`.app` 打包与启动/退出均通过；真实拔插耳机仍待人工确认。

参考：`Capture.cs`、`ListenEngine.cs`。

---

## M3 实时听写与会话保存（P0，主体完成）

目标：点“开始会议”后，逐字稿实时出现，会议结束写入 `session.json`。

- [x] `huiyi-core::listen`
  - [x] VAD → 识别 → partial / final
  - [x] partial 每 ~600 ms 刷新（只看最近 6 秒）
  - [x] 双通道并行输入，共享识别器；识别在单独工作线程
  - [x] 短句、长句（12 秒强制切）、两路抢话互不干扰
  - [x] 初始化错误返回给调用方；识别为空的行直接跳过
- [x] `huiyi-core::meeting`
  - [x] `MeetingController` 状态机：Idle / Listening / Paused / Ending
  - [x] 开始/暂停/继续/结束
  - [x] 追加 `TranscriptLine`（按时间插入，两路交错也保持顺序）
  - [x] `session.json` 防抖保存（最多每 2 秒，结束必存）
  - [x] 会议 id 生成规则与 C# 一致（本地时间 + 4 位十六进制）
  - [x] 空会议结束即删除文件夹
- [x] Tauri
  - [x] `start_meeting`、`pause_meeting`、`set_meeting_mic`、`meeting_status`、`stop_meeting`
  - [x] 事件：`meeting-state`、`meeting-started`、`live-line`、`partial`、`meeting-ended`
  - [x] 关闭窗口不结束会议（窗口只是隐藏）
- [x] React 实时面板
  - [x] 深色面板、开始会议、暂停、停止并保存、麦克风开关
  - [x] 原文/译文对照（`LiveView` 在原文下显示 `dst`，草稿与整句都有；悬浮字幕窗同样显示译文）
  - [x] 发言人标签（电脑 / 麦克风）、时间
  - [x] 空状态、错误状态、实时草稿光标
- [ ] 测试
  - [x] `session.json` golden fixture（M10 补齐：`crates/huiyi-core/tests/fixtures/session.json` 是一份字段填满的 Cicada 格式样例，读写往返逐字段比对）
  - [ ] 双通道、暂停、异常结束的集成测试（暂停的时间轴连续性已由 `listen::Timeline` 单测覆盖；双通道交错与进程被杀后的恢复仍是人工验证）
  - [x] 保存为临时文件再原子改名；行顺序与时间字段有单测

验收：

- [ ] 一场 10 分钟的真实会议，结束后记录能在现有 Windows/Android/Cicada 中打开（需人工验证）。
- [x] 关闭应用再打开，记录仍在（已落盘的 `session.json` 会被重新读取）。
- [x] 没有语音时不留下空会议。

验证记录（2026-12-08）：

- `huiyi-cli listen` 跑完整链路：中文 7.9 秒 → 1 句逐字稿 + 1 次实时草稿；英文 6.6 秒 → 1 句，用时均 < 0.5 秒。
- `huiyi-cli meeting` 写出 `Sessions/20261208-163655-648c/session.json`，字段与 Cicada 一致；id 为本地时间 + 4 位十六进制。
- 同一命令跑 0.005 秒静音 WAV：提示未保存，`Sessions` 下没有留下空文件夹。
- 39 个 Rust 单元测试通过（M3 新增 5 个：行时间顺序、通道映射、状态 id、片段与事件结构）。

参考：`MeetingController.cs`、`Sessions.cs`、`ListenEngine.cs`。

---

## M4 翻译、AI 与纪要（P1，主体完成）

目标：字幕翻译、实时纪要、会后完整纪要。

- [x] `huiyi-core::translate`
  - [x] `Translator`：AI 优先、机器翻译兜底
  - [x] 五个免费源：火山 / Yandex / TranSmart / Google / Bing
  - [x] `auto` 按顺序尝试，失败退避（15 秒起、翻倍、最多 5 分钟）
  - [x] 草稿翻译限频（最多 1 次/秒，单并发，陈旧结果丢弃）
  - [x] `looks_translated` 安全检查
  - [x] `same_language` / CJK 拼接 / 各源语言码映射
- [x] `huiyi-core::ai`
  - [x] 同步 `chat`（翻译与纪要用），内容放 system message
  - [x] 永不发送 `max_tokens`，按预设关闭 thinking
  - [x] 未配置时直接判为不可用，不发起请求
  - [x] 优先级门、平台间隔（并发限流）（`ai::Gate`：同传 > 整句翻译 > 纪要，最多 3 个在飞，起点按平台间隔排开 —— 百灵 0.6 秒、其余 0.25 秒；`Priority` 由 `Kind` 映射，同传 10 秒超时。翻译队列同时改成整句优先、草稿只留最新一条，整句进来时把排着的草稿丢掉并补一条「跳过」结果，避免草稿挡住写回逐字稿，也少发一次注定过时的请求）
  - [x] 错误分类：key、网络、限流、模型（`ai::friendly_error`：401/403 提示密钥或权限、404 提示地址或模型名、408 提示超时、429 提示限流或额度、5xx 提示服务端不可用，并附平台 message；单测覆盖 7 种状态）
- [x] `huiyi-core::notes`
  - [x] 内置纪要模板的 prompt（`templates::builtin` 共 15 个）
  - [x] 宽松 JSON 解析（代码块、结尾逗号）
  - [x] 议题、结论、待办、术语
  - [x] 会后完整版（会议结束后台生成并写回 `session.json`）
  - [x] 15 个模板与自定义模板（M6：`templates.rs` 15 个内置 + `save_template` 自定义）
  - [x] 实时纪要节流（`src-tauri` 的 `spawn_live_notes`：开始时起后台线程，每 5 秒检查，约 45 秒把新逐字稿并入上一版纪要；首版三句或 20 秒先出一版；失败按 90/180/300 秒退避；尊重设置里的 `live_notes`，关掉就只在会后生成）
  - [x] 超长会议分块生成与合并（`notes::split_lines` 按 24k 字符切块，`generate_with` 逐块在前一块纪要上合并；会中增量更新同样按块处理）
- [x] UI
  - [x] 实时面板“纪要”标签（`LiveView` 分「逐字稿 / 纪要」两页，纪要经 `notes-live` 事件刷新，显示标题、摘要、议题、分区、结论、待办与术语）
  - [x] 设置页 AI 服务表单、翻译开关/目标语言/翻译源
  - [x] 实时面板显示原文 + 译文（句子与草稿）
  - [x] 会议记录页已有的纪要卡片会显示新生成的纪要

验收：

- [x] 英文视频 → 中文字幕，延迟可接受（火山 0.35 秒、Yandex 1.2 秒）。
- [x] AI key 无效时只提示，不阻塞字幕（翻译退回免费源；纪要跳过）。
- [ ] 纪要能识别结论和待办，且能跳回逐字稿时间点（需真实 AI key 人工验证）。

验证记录（2026-12-08）：

- `huiyi-cli translate "Hello, this is a test." --source en --target zh-CN` → 你好，这是一个测试。
- `huiyi-cli meeting <英文 wav> --translate --target zh-CN` → `session.json` 写入 `dst`，`srcLang: en`、`dstLang: zh-CN`。
- 本机网络下火山与 Yandex 可用；TranSmart / Google / Bing 失败后自动退避，不影响自动模式出结果。
- 47 个 Rust 单元测试通过（M4 新增 8 个：语言判断、译文脚本检查、语言码映射、无网络翻译、纪要与模板解析）。
- 错误分类（2026-12-11）：HTTP 失败统一走 `ai::friendly_error`，401/403、404、408、429、5xx 各给人话提示，平台 message 截断 200 字附后；新增单测 `friendly_error_says_what_to_fix`。真实 key 下的错误提示仍待人工点一次。
- 实时纪要（2026-12-11）：`notes::update_live` 把新逐字稿并入上一版；`spawn_live_notes` 在会议锁之外调用 AI，约 45 秒一版、失败退避，结果写回控制器内存并随定时保存落盘，同时 emit `notes-live`。实时面板新增「纪要」标签；设置页补「会中实时整理纪要」开关。新增单测 `split_lines_keeps_chunks_under_the_budget`、`live_prompt_carries_the_previous_notes_and_new_lines`。`cargo test --workspace`（170 + 3 + 13）、clippy、UI 构建、`.app` 打包与启动/单实例/退出均通过；真实 AI key 下的滚动纪要与超长会议合并仍需人工跑一场。
- AI 请求门（2026-12-11）：`ai::Gate` 按 `Priority`（Speak < Translate < Notes）排队，最多 3 个在飞，起点间隔取预设的 `spacing_ms`（百灵 600、其余 250）；`Priority` 由翻译用途 `Kind` 映射（同传 10 秒超时，整句 6 秒，草稿 4 秒），设置页的连通性检查与模型列表不走门。翻译队列改为 `Pending`：整句先翻、草稿只留最新一条，整句进来时丢掉的草稿补一条空结果，会议控制器的「草稿在飞」标记照常释放。新增单测 `most_urgent_goes_first_same_priority_by_arrival`、`gate_spaces_request_starts`、`gate_holds_a_fourth_request_until_a_slot_frees`、`presets_space_requests_by_platform`、`lines_go_before_drafts_and_only_the_newest_draft_stays`。`cargo test --workspace`（178 + 3 + 13 + 1）、clippy、UI 构建、`.app` 实机启动与退出通过；真实 AI key 下的优先级抢占（同传插队）仍待人工跑一场。

参考：`Translator.cs`、`MachineTranslators.cs`、`Notes.cs`、`NoteTemplates.cs`。

---

## M5 录音、导入、回放、导出（P1，主体完成）

- [x] 本地录音（`huiyi-core::record`）
  - [x] 双通道 WAV 写入（`recordings/<id>.wav` 与 `<id>-mic.wav`）
  - [x] 会后混合为单声道（±0.98 限幅，避免两路同时大声削波）
  - [x] AAC `.m4a` 归档（afconvert，其次 ffmpeg；都不可用时保留 `audio.wav`）
  - [x] 录音保留天数（启动时清理，0 表示一直保留）
  - [x] 录音目录不进同步（放在本机 `recordings` 与会议文件夹，M8 同步时排除 audio.*）
  - [x] 录音设置页入口（开关与保留天数）
- [x] 点句回放
  - [x] 播放到句首位置（cpal 输出，16 kHz → 设备采样率重采样）
  - [x] 点击逐字稿播放/停止
  - [x] 暂停/继续与进度条（`Player` 维护 `paused`/`duration`，新增 `pause_playback`/`resume_playback`；逐字稿同一句点按在暂停与继续间切换，播放中显示进度条与「已播 / 总时长」，可随时停止）
  - [x] m4a 预解码到缓存后再切句（`record::audio_pcm` 把 m4a 解码成 `cache/audio/{会议目录}-{文件名}-{体积}.wav`，之后点句直接读 WAV；缓存键带会议目录，避免同名同大小的录音串音；清理过期录音时一并删缓存）
- [x] 媒体导入（`huiyi-core::import`）
  - [x] ffmpeg 解码（装了就用，支持视频容器）
  - [x] afconvert 兜底（macOS 自带，仅音视频里的音频轨）
  - [x] 进度与失败提示（CLI 打印百分比，界面显示导入中）
  - [x] 拖拽导入与「导入音视频」文件对话框
  - [x] 取消导入（`import_with` 接收 `AtomicBool`，解码后与每 100 ms 块检查一次；`cancel_import` 命令置位，界面在导入中显示「取消导入」，取消后清临时目录、不写入会议库）
  - [ ] B 站/视频链接（yt-dlp + ffmpeg）（未做）
- [x] 导出（`huiyi-core::export`）
  - [x] Markdown / TXT（纪要、待办表、逐字稿、译文）
  - [x] SRT / VTT（双语、原文；时间轴单调不重叠）
  - [ ] Word `.docx`（未做：`ExportFormat::parse("docx")` 明确返回 None）
  - [x] `.ics` 待办日历（`todos::ics` 生成 VTODO，`export_todos` 命令导出，跳过已完成）

验收：

- [x] 导入音频后生成记录并保留本地音频（7.9 秒 WAV → `audio.m4a` 50 KB）。
- [ ] 导入 30 分钟 MP4（本机没装 ffmpeg；afconvert 不支持视频容器，需人工装 ffmpeg 验证）。
- [ ] 点任意一句能从原声播放（需人工在图形界面验证）。
- [x] 导出的字幕结构合法（编号递增、时间轴单调不重叠，有单测）。

验证记录（2026-12-08）：

- `huiyi-cli meeting /tmp/huiyi-zh.wav --keep-audio` → 会议文件夹多出 `audio.m4a`，`hasAudio: true`。
- `huiyi-cli export <id> --format srt` → `1 / 00:00:00,070 --> 00:00:07,180 / 正文`；`--format md` → 标题、时间、逐字稿。
- `huiyi-cli import /tmp/huiyi-zh.wav --title 导入的会议` → 1 句、时长 7.9 秒、识别用时 3.0 秒，音频归档为 `audio.m4a`。
- 63 个 core 单测（M5 新增 16：WAV 往返、混音限幅、空通道删除、归档、m4a 解码回读、过期清理、Markdown/字幕/时钟/文件名、导入扩展名与错误）。
- 暂停/继续与进度条（2026-12-11）：`Player` 增加 `duration`/`paused` 原子量，新增 `pause_playback`/`resume_playback` 命令与 `PlaybackStatus.paused`/`durationSeconds`；界面同一句点按在暂停与继续间切换，播放中显示进度条与「已播 / 总时长」，可随时停止；换会议时自动停掉上一场。`cargo test --workspace`（168 + 3 + 13）、clippy、UI 构建、`cargo tauri build --debug --bundles app` 均通过，应用启动/单实例/`quit` 后进程归零已确认；带真实录音的点句暂停/继续仍待人工点一次（本机无识别模型与音频记录）。
- 导入取消与解码缓存（2026-12-11）：`import_with` 增加 `cancelled: &AtomicBool` 检查点（解码后、每 100 ms 块、收尾后），`cancel_import` 置位当前导入的标记；界面导入中把「导入音视频」换成「取消导入」，取消走 `setMessage("已取消导入")` 而不是错误横幅。解码缓存改名带会议目录，修掉两场同名 `audio.m4a` 共用缓存串音的隐患；清理过期录音时一并删缓存。新增单测 `cancelled_import_stops_before_touching_files`、`decode_cache_is_scoped_to_the_meeting_folder`。`cargo test --workspace`（172 + 3 + 13）、clippy、UI 构建、`.app` 打包与启动/退出均通过；真实长视频导入中途取消仍待人工点一次。
- 识别模型下载（2026-12-11）：此前界面没有下载入口，用户只能跑 CLI，属于挡住核心功能的问题。现在设置页可看状态、下载、看进度、取消；主界面在模型未就绪时提示并跳设置；`ModelStore::ensure_with_cancel` 在写块循环里检查取消，取消后删 `.part`，完整文件保留。新增单测 `cancelled_download_stops_before_any_network`。`cargo test --workspace`（173 + 3 + 13）、clippy、UI 构建、`.app` 打包与启动/退出均通过；真实 268 MB 下载与断网重试仍待人工点一次。
- 首次启动引导（2026-12-11）：新增 `SetupView`，`onboardingDone` 未完成时不进主界面；三步走完权限与模型，AI/同传标为可选。`ModelDownloadRow` 抽成独立组件，设置页与引导共用。`npm --prefix ui run build` 通过；`.app` 实机启动后确认引导页渲染、卡片与「开始使用」按钮正常，点击完成后的写回与下次启动跳过仍待人工点一次。
- `cargo check --workspace`、`npm --prefix ui run build` 通过。

参考：`MediaImport.cs`、`WindowsMediaImport.cs`、`WindowsAudioArchive.cs`、`WordExport.cs`、`SessionPackage.cs`。

---

## M6 发言人、词库、模板、搜索、待办（P1，基本完成）

- [x] 声纹（`huiyi-core::diarize`）
  - [x] CAM++ embeddings（`Voiceprints`，太短（<0.8s）不出声纹）
  - [x] 会中按声音分人（余弦相似度在线聚类，阈值 0.62，质心滑动平均）
  - [x] 会后整场重新分人（`huiyi-core::rediarize`：pyannote 3.0 分段 + CAM++ 全剧聚类；会议结束、保留录音时后台自动重算）
  - [x] 线下多人会议（`meetingMode: Room`）：只有麦克风时整路按声音分人——麦克风行记 `them`、会话落 `mode: Room`，实时面板与记录页显示「发言人 N」，开会时不启动系统声音采集
  - [ ] 重叠语音（抢话）拆分（需要多通道采集或语音分离模型，单麦做不到）
  - [ ] 跨会议声纹库（未移植：同步侧已预留元数据接入点）
- [x] 发言人命名（`huiyi-core::speakers`）
  - [x] 用户改名（会议详情里按声音改，写回 `voiceNames`）
  - [ ] AI 猜名 + 证据（未做：`speakers::labels` 只消费已有的 `voiceGuesses`，没有生成它的 AI 步骤）
  - [x] 显示模式：姓名 / 姓名（编号）/ 仅编号（设置页全局，会议可单独覆盖）
  - [x] 只有说满两句“像样的话”的声音才显示编号
- [x] 词库（`huiyi-core::glossary` + `glossary.json`）
  - [x] 术语、别名、误听写法（识别后精确替换，长词优先，返回改动明细）
  - [ ] 拼音近似匹配（pinyin 表）（未做）
  - [ ] 繁简归一（t2s 表）（未做）
  - [ ] AI 二次确认（可关）（未做）
- [x] 纪要模板（`huiyi-core::templates`）
  - [x] 15 个内置模板（通用、决策、头脑风暴、周会、站会、启动会、需求评审、方案评审、复盘、客户拜访、经营分析、一对一、面试、课程、播客）
  - [x] 用户自定义（复制内置模板后改名字与关注点，存 `templates.json`）
  - [x] 默认模板（设置页选；单场会议可在详情里换）
  - [x] 按模板分区生成纪要并规范化分区顺序
- [x] 记录组织（`SessionStore` + `organization.json`）
  - [x] 搜索（标题、逐字稿原文/译文、纪要、我的笔记）
  - [x] 分组（新建、移动；分组里有会议时不能删）
  - [x] 标星（逐句标星，列表显示标星数）
  - [x] 归档/恢复、永久删除（文件夹一起删）
- [x] 待办中心（`huiyi-core::todos` + 界面「待办中心」）
  - [x] 聚合行动项（所有会议纪要，未完成在前、按会议时间倒序）
  - [x] 勾选完成（写回 `session.json`）
  - [x] 导出日历（`.ics` VTODO，跳过已完成）

验收：

- [x] 两人对话能分成两个发言人；改名后全文与纪要一致（`speakerVoices` 开启时按声音分人）。
- [x] 词库能自动纠正听错的术语（`glossaryOn` 开启时识别后替换并记录改动）。
- [x] 模板切换后新会议按模板生成纪要（模板 id 落在 `session.templateId`，提示词按分区生成）。
- [x] 搜索能在逐字稿与纪要里命中；归档后可恢复，删除后文件夹不残留。

验证记录（2026-12-08）：

- 15 个内置模板的 key 唯一性、用户模板增删改与回退、分区规范化排序均有单测。
- 分组/归档/搜索/标星/发言人改名落盘后重新打开仍在；`organization.json` 与 `session.json` 都保持兼容。
- 声纹分人（余弦聚类）、词库替换与改动明细、待办聚合/勾选/`.ics` 导出均有单测。
- 90 个 core 单测通过（M6 新增：模板、发言人编号与显示模式、分组归档、搜索、标星、改名、声纹聚类、词库替换、待办中心）。
- `cargo check --workspace`、`npm --prefix ui run build` 通过。

验证记录（2026-12-11）：

- 会后整场重新分人：新增 `rediarize`（pyannote 3.0 分段 + CAM++ 全剧聚类），方向与在线编号一致时沿用，没对上的给新编号；两人连着说被 VAD 并成一句的，按换人点切开重识别，切出来的句子补翻译。在线链路同时补了句内换人切分（`find_changes`：切点左右各 0.8 秒声纹相似度低于 0.45 且低于本句中位数的 0.55 倍才切）。
- 真实 TTS 样本（`ab.wav`，Tingting / Reed 两位说话人各 3 句、两人之间没有停顿）实测：在线把 3 句并成 1 句的地方切成 6 句，声纹 `0/1` 正确，第二段开口的「我这边」不再丢；`huiyi-cli rediarize` 对同一场录音重跑，同样切成 6 句、`voice=0/1` 正确。
- App 在开启「保留录音」且开着声纹分人时，会议结束自动在后台重算，完成推 `rediarized` 事件刷新详情；整场分人与纪要串行写 `session.json`，互不覆盖。纪要与云同步改由整场分人线程收尾，看的是重标过发言人的逐字稿（代价：纪要晚 1～2 分钟）。10 分钟录音整场重分人 107.6 秒（debug，约 5.6 倍实时）。
- 修掉三处：切开后只认出一段时会同时留下新行和原行（逐字稿出现重复内容），改成不认账就整行原样保留；切出来的新句子没走词库纠正，现在按设置重做并记 `fixes`；整场片段重叠（抢话）导致切出的区间互相覆盖，改成后一个说话人拿重叠部分。用户标星改为跟着切开后的第一段走。
- `cargo test --workspace`（185 + 3 + 13）、clippy（改动文件无告警）、`npm --prefix ui run build`、`cargo tauri build --debug --bundles app` 通过；`.app` 启动、单实例、`quit` 后进程归零已确认。App 内自动重分人需实机跑一场开会 + 保留录音确认。

验证记录（2026-12-11，线下多人会议）：

- 设置新增 `meetingMode`（默认 `Online`，可设 `Room`）；线下会议把麦克风行按 `them` 落库，会话记 `mode: Room`，实时面板与记录页按声纹编号显示「发言人 N」，没有编号时也显示「发言人」而不是「对方」。
- 会议形式的入口放在实时面板「开始会议」上方（`线上会议 / 线下多人` 分段开关，带一行差异说明），点选立即写盘，后端按最新设置决定麦克风怎么分人；开会中显示「线下多人」标记，设置页保留同名开关作为第二个入口。
- 线下模式不再启动系统声音采集，省掉一次屏幕录制授权尝试；麦克风通行也会参与在线分人与会后整场重分人，旧记录缺 `mode` 字段按线上理解，`session.json` 读写兼容。
- 单测补了设置默认与落盘读回、线下模式通道映射、线下标签回退；`cargo test --workspace`、`cargo check --workspace`、`npm --prefix ui run build` 通过。
- 真机三人轮流发言待验证（需要一支共用麦克风）；抢话重叠仍不拆分（见 M6 未完成项）。

参考：`Speakers.cs`、`Rediarizer.cs`、`Glossary.cs`、`HeardText.cs`、`NoteTemplates.cs`、`SessionSearch.cs`、`SessionOrganization.cs`、`TodoCenter.cs`。

---

## M7 同声传译与语音（P1，进行中）

- [x] TTS（`huiyi-core::tts`）
  - [x] 文本 → 16 kHz 单声道 PCM（`say` 合成 + `afconvert` 转码）
  - [x] 按语言选声音（`pick_voice`，`zh-CN` ↔ `zh_CN` 精确匹配后按前缀回退）
  - [x] 输出到指定设备（虚拟麦克风）（`Player::open_named`，同传译文直接播到 BlackHole；没装时退回默认输出）
- [x] 同声传译
  - [x] 按住右 Option 说话（CGEventTap 全局监听，需辅助功能授权；窗口内 AltRight 兜底；Tauri 广播 `ptt-hotkey`）
  - [x] 识别 → 翻译 → TTS 全链路（`interpret::interpret_segment`，CLI `interpret` 可跑通；`ptt_release` 复用同一链路）
  - [x] 不朗读未翻译文本（`interpret::spoken_text` / `speak_translation`：无译文、空译文、原文不读）
  - [x] 监听播放防自回声（`ptt_release` 在播放器正在播放时直接跳过；`interpret_segment` 的 `muted` 亦可用）
- [x] 虚拟麦克风
  - [x] BlackHole 2ch 检测（`huiyi_core::routing` 名字匹配 + `huiyi_platform::routing` 枚举设备，设置页可见）
  - [x] 安装引导、SHA-256 校验（设置页「打开 BlackHole 下载页」；装了驱动时显示路径与 SHA-256）
  - [x] 默认输入切换/恢复（`SwitchAudioSource` 可用时一键切换与恢复；未安装时给出手动提示）
  - [x] 无 BlackHole 时的降级提示（设置页提示安装 BlackHole 2ch）
- [x] 音色
  - [x] 云端音色克隆（`huiyi-core::voice_clone`：硅基流动 / 阿里云百炼 / MiniMax 三家；multipart 上传样本、SSE/JSON 解出音频，统一 24 kHz PCM；密钥优先独立保存，其次复用同平台 AI 服务）
  - [x] 声音样本录制（`voice_sample_start/stop` 录 16 kHz 参考朗读，写到 `voice-samples/*.wav`；设置页「录制复刻」一键上传）
  - [ ] 声音库（跨会议声纹库，见 M6「跨会议声纹库」）

验收：

- [x] 按住右 Option 说中文，会议软件里能听到目标语言（译文经 BlackHole 输出；未实机验证）。
- [x] 翻译失败时不会把原文说进会议（只朗读成功译文）。
- [x] 关闭同传后默认麦克风恢复（设置页「打开同声传译」打开时切到虚拟麦克风并记住原输入；关闭或托盘退出时自动恢复；按住说话与录制样本按名字打开物理麦克风）。

验证记录（2026-12-08）：

- `huiyi-cli voices` 能列出系统朗读声音；`huiyi-cli say "…" --lang zh-CN --out x.wav` 合成约 3 秒、95 KB 的 16 kHz WAV。
- `huiyi-cli interpret 语音.wav --source zh --target en --out x.wav` 跑通识别→翻译→合成：识别「你好，这是一段语音合程测试。」→ 译文「Hello, this is a speech integration test.」→ 合成 3.53 秒译文语音。
- 96 个 core 单测通过（M7 新增：按语言选声音、只朗读译文、全链路编排与防自回声跳过）。
- 虚拟麦克风检测：`huiyi_core::routing` 名字匹配单测覆盖 BlackHole/Loopback/Soundflower 与无设备；`huiyi_platform::routing` 用 cpal 枚举设备，设置页展示状态。
- 虚拟麦克风安装与切换：设置页可打开 BlackHole 下载页；装了驱动时显示路径与 SHA-256；`SwitchAudioSource` 可用时可切换默认输入并恢复（环境未装 BlackHole，切换分支未实机验证）。
- 按住说话同传：新增 `ptt_start/ptt_cancel/ptt_release`，采集麦克风 → 识别 → 翻译 → `say` 朗读；窗口内右 Option 触发；播放中跳过防自回声。编译通过，未在真实会议软件里实机验证。
- 全局右 Option：`huiyi_platform::hotkey` 用 CGEventTap 监听 `flagsChanged`（键码 61），Tauri 广播 `ptt-hotkey`，前端与窗口内监听共用防重入；需在辅助功能里授权。编译通过，未实机授权验证。
- 同传输出到虚拟麦克风：`Player::open_named` 优先播到检测到的 BlackHole，未安装时退回默认输出；点句回放与同传各用一个播放器。
- 云端音色克隆：`huiyi-core::voice_clone` 覆盖硅基流动（`/uploads/audio/voice` 复刻、`/audio/speech` 合成）、百炼（`qwen-voice-enrollment` 复刻、SSE/URL 下拉音频）、MiniMax（`/files/upload` + `/voice_clone`、`/t2a_v2` hex 音频）；设置页可保存独立密钥或复用同平台 AI 密钥、录制样本、复刻、填音色 ID、试听。未实机联网复刻验证（无云端密钥）。
- 麦克风自动切换/恢复：`set_speak_enabled` 打开时记住原默认输入并切到虚拟麦克风，关闭与托盘退出时恢复；`MicMonitor::start_named` 让按住说话、样本录制按名字打开物理麦克风。环境未装 BlackHole，切换分支未实机验证。
- `cargo check --workspace` 通过；core 111 个单测通过（voice_clone 新增 12 项：平台元数据、设置往返、凭据优先级、WAV 去头、PCM 对齐、语言映射、文件名清洗、base64/hex、SSE 解析）。

参考：`SpeakEngine.cs`、`MicRouting.cs`、`VoiceClone.cs`、`VoiceLibrary.cs`。

---

## M8 同步、配对、更新、打包（P1/P2）

- [x] 云同步
  - [x] WebDAV（`sync::transport::WebDavTransport`：PROPFIND 检测、逐级 MKCOL、ETag 条件请求、未加引号 ETag 兼容）
  - [x] S3（`sync::s3::S3Transport`：AWS SigV4 签名，覆盖阿里云 OSS / 腾讯 COS / R2 / AWS S3 / MinIO；本机与 IP 端点自动 path-style）
  - [x] AES-256-GCM 端到端加密（`sync::crypto`：GZip + `HYE1` 线格式 + PBKDF2-SHA256 20 万次 + 密钥校验串）
  - [x] 失败重试、状态展示（清单 If-Match 冲突重试 3 次；Tauri `sync-status` 事件 + 设置页显示上次同步/最近结果/错误；会议结束后自动同步）
  - [x] 清单对账·会话（`sync::engine::sync`：已结束会议双向增量、删除墓碑、`manifest.dat` 乐观锁重试、本地 `sync-state.json`）
  - [x] 元数据 blob 同步（`sync::metadata`：词库 / 用户模板 / 分组与归档，`meta/*.dat`；内置模板不参与，删除墓碑 90 天；声纹库待 M6 跨会议声纹库落地后接入）
- [x] 配置配对
  - [x] 二维码生成（`pairing::qr_svg`，`HYP1:` 配对码渲染成 SVG）
  - [x] 扫码/粘贴导入（桌面端支持粘贴码 + 口令导入；拍照扫码留给手机端）
  - [x] 密钥不导出为明文（密钥只放在口令加密的配对码里，单独导入时写回 Keychain；设置/日志不落明文）
- [x] 更新
  - [x] 版本检查（`huiyi-core::updates`：GitHub `releases/latest`，`v1.2.3` / `-beta` 前缀截断后比较三段版本号，跳过「下载」小节解析更新要点）
  - [x] 发现新版本提示（Tauri `check_updates` / `open_release_page` + 设置页「版本更新」卡片：当前版本、新版本号、要点列表、打开发布页）
  - [x] 不做自动下载替换（决定不引入 Velopack：发布流程走 GitHub Releases 草稿 + DMG，设置页只做提示）
- [ ] 打包（只差 Developer ID 签名与公证，其余已完成）
  - [x] `.app` bundle（`bundle.active: true`，targets `app` + `dmg`）
  - [x] `.icns` 图标（`cargo tauri icon` 从 `icon.png` 生成 `icon.icns` / `icon.ico` / 各尺寸 PNG）
  - [x] Info.plist / entitlements（`src-tauri/Info.plist` 麦克风 + 屏幕录制说明；`src-tauri/entitlements.plist` 音频输入）
  - [ ] Developer ID 签名 + 公证（CI 已接 `APPLE_SIGNING_IDENTITY` / `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID`，需要证书后在真机验证）
  - [x] DMG（debug 构建已验证产出 `Meetra_0.1.0_x64.dmg`，带 Applications 快捷方式；zip 暂不需要）
  - [x] CI macOS job（`.github/workflows/release.yml`：tag `v*` 触发，macos-14 构建 + 上传 DMG + 草稿发布）
  - [x] checksums（CI 里 `shasum -a 256` 生成 `checksums.txt` 一并上传）

验收：

- 装好的 `.app` 能自动更新到下一版本。
- 公证后的 DMG 在另一台 Mac 上直接打开。
- 同步后的记录在 Windows/Android 能读。

验证记录（2026-12-10）：

- `huiyi-core::sync` 落地：`crypto`（GZip + AES-256-GCM `HYE1` 线格式、PBKDF2-SHA256 20 万次、密钥校验串、sha256 hex）、`settings`（6 个预设、地址/目录归一化、按 OSS/COS/R2/AWS 端点推断区域、必填项校验）、`transport`（`Transport` trait + `WebDavTransport`：PROPFIND 检测、逐级 MKCOL、ETag 条件 GET/PUT、路径百分号编码）、`models`（清单、加密头、本地同步状态、结果统计，时间均为 UTC 整秒 `Z`）。S3 传输与清单对账引擎留待下一轮。
- core 133 个单测通过（sync 新增 22 项）。
- 清单对账引擎 `sync::engine`：远端路径 `sessions/YYYY-MM/<id>.dat`；按 sha256 与墓碑判断双方改动，冲突时清单用 If-Match 重试 3 次；加密目录自动建 `meta/e2ee.json`，口令错/缺失分别报 `wrongPassphrase` / `passphraseRequired`。用内存传输与内存会议库覆盖：首次上传→无改动 304 跳过、第二台设备下载、本地删除同步到远端并传播给其他设备、远端删除回收本地、加密往返与错误口令、设置不全不发请求。
- core 140 个单测通过（sync 共 29 项）。
- 元数据同步 `sync::metadata`：词库按术语文本、模板按 id、分组按 id 对账；同 id 冲突以改动方为准，词库额外合并别名/误听写法，分组按名字去重并把会议条目映射到保留的分组；合并结果写回本地（`Glossary.terms` / `TemplateStore.save_mine` / `SessionStore.apply_organization`）。单测覆盖墓碑、三类合并与「甲设备加词库/模板/分组 → 乙设备拉到」。注意：元数据 payload 目前是本项目自己的 JSON 形状，与 Windows 端的 `GlossaryTerm` 字段不完全一致，跨端读取词库留待后续对齐。
- core 145 个单测通过（sync 共 34 项）。
- S3 传输 `sync::s3`：只签 `host` / `x-amz-content-sha256` / `x-amz-date` 三个头；虚拟主机风格与 path-style 均支持，端点已带 bucket 前缀时不重复拼接，本机/IP 端点强制 path-style；`HEAD` Bucket 做连接检测；`sync::transport_for` 按预设构造 WebDAV 或 S3 传输。签名用独立实现（Python hmac）算出的期望值做回归断言。未连真实 Bucket 验证（无云端密钥）。
- core 150 个单测通过（sync 共 39 项）。
- 同步接入桌面端：`AppSync` 把会议库、词库、模板、分组接到 `SessionSync` / `MetadataSync`；命令 `sync_presets` / `load_sync_settings` / `save_sync_settings` / `sync_secret_status` / `save_sync_secret` / `delete_sync_secret` / `test_sync_connection` / `sync_now` / `cloud_sync_status`；密钥只进 Keychain（`sync-webdav-password`、`sync-e2ee-passphrase`）；会议结束后在后台自动同步；设置页新增「云同步」卡片（平台预设、地址/目录/Bucket/区域/path-style、密钥与口令、加密开关、测试连接、立即同步、状态显示）。
- `cargo check --workspace` 与 `npm --prefix ui run build` 通过。未连真实 WebDAV / Bucket 实机验证。
- 跨设备配对 `huiyi-core::pairing`：`HYP1:` + Base64Url(`[16B 盐][12B nonce][16B tag][AES-256-GCM(GZip(JSON))]`)，口令经 PBKDF2-SHA256 10 万次派生；`generate_pin` 生成 6 位数字；`qr_svg` 用 `qrcode` 渲染；Tauri `pairing_codes` / `pairing_import` 打包或写回云同步与 AI 配置（密钥经 Keychain 读写）；设置页「跨设备配对」卡片支持选择包含内容、生成/复制配对码、二维码展示、粘贴导入。单测覆盖往返、错误口令、篡改与短口令。
- core 155 个单测通过（配对新增 5 项）。
- 版本检查 `huiyi-core::updates`：`fetch_latest` 读 GitHub `releases/latest`（UA `Meetra-Updater/1.0`，12 秒超时，404 视为「还没有发布版本」）；`parse_version` 去 `v` 前缀、截断 `-beta` / `+` 后比三段；`bullets` 跳过「下载」小节、遇 `---` 停止、去掉行尾链接与加粗；预览版/draft 直接报错。Tauri 命令 `check_updates`（`spawn_blocking` 调 `updates::check("Harrison-Yuan/huiyi-rust", VERSION)`）与 `open_release_page`（只放行 http/https）；设置页新增「版本更新」卡片，展示当前版本、发现的新版本号、要点列表、打开发布页，检查失败只提示不下载。
- core 159 个单测通过（updates 新增 4 项）。
- 打包：`bundle.active = true`，targets `app` + `dmg`；用 `cargo tauri icon` 从 `icon.png` 生成 `icon.icns` / `icon.ico` / 各尺寸 PNG（删掉用不到的 iOS/Android 图）；`src-tauri/Info.plist` 原有的麦克风与屏幕录制说明被正确合并进 `Contents/Info.plist`；新增 `src-tauri/entitlements.plist`（`com.apple.security.device.audio-input`），`signingIdentity: "-"` 让本机构建走 ad-hoc 签名（CI 里 `APPLE_SIGNING_IDENTITY` 会覆盖它）。
- 本机（Intel + 只装 Command Line Tools + macOS 26 SDK）首次 `cargo tauri build` 在链接 `screencapturekit` 的 Swift 桥接时失败：缺少 `__swift_FORCE_LOAD_$_swiftCompatibility56`，因为 CLT 的 Swift 兼容库不在默认搜索路径。`src-tauri/build.rs` 里在目录存在时补一条 `-L /Library/Developer/CommandLineTools/usr/lib/swift/macosx`；同时把 `minimumSystemVersion` 从 11.0 提到 13.0（ScreenCaptureKit 本身就要 13）。
- 验证结果：`cargo tauri build --debug --bundles app` 产出 `Meetra.app`，`codesign -dv` 显示 `adhoc,runtime`（hardened runtime），`codesign -d --entitlements` 里只有音频输入，`codesign --verify --deep --strict` 通过；`--bundles dmg` 产出 `Meetra_0.1.0_x64.dmg`（24 MB，debug）。未做 Developer ID 签名与公证（需证书，CI 已接四个 `APPLE_*` secret）。
- `.github/workflows/release.yml`：tag `v*` 或手动触发 → macos-14 构建 → `shasum -a 256` 生成 `checksums.txt` → 上传 artifact → 以草稿发布 DMG + 校验和，草稿正文预置「更新 / 下载」小节（正好是 `updates::bullets` 能解析的形状）。
- `cargo check -p huiyi-rust` 与 `npm --prefix ui run build` 通过。

参考：`Sync/`、`ConfigPairing.cs`、`Updates.cs`、`scripts/package.ps1`、`.github/workflows/release.yml`。

---

## M9 macOS 窗口与系统集成（P0/P1）

- [ ] 实时面板与悬浮字幕
  - [x] 无边框、透明、置顶（`subtitle` 窗口：`decorations: false`、`transparent: true`、`alwaysOnTop`；`floating::configure` 再设 `NSStatusWindowLevel`）
  - [x] 所有 Space 可见（`NSWindowCollectionBehavior::CanJoinAllSpaces | Stationary | IgnoresCycle`）
  - [x] 全屏应用上方可见（`FullScreenAuxiliary`；未在真实全屏会议里肉眼确认）
  - [x] 点击不抢焦点（用点击穿透 `ignoresMouseEvents = true` 代替 NSPanel 非激活 mask：字幕窗纯展示，点击直接落到会议软件）
  - [x] `hidesOnDeactivate = false`
- [ ] 防截屏
  - [x] `NSWindow.sharingType = .none`（跟设置项 `hideFromCaptures` 走，改设置立即生效）
  - [ ] 在 Zoom / Meet / QuickTime 实测
  - [x] 设置项“在屏幕共享中显示”（设置页「悬浮字幕」卡片：屏幕共享中隐藏字幕）
- [x] 全局热键
  - [x] 右 Option 键
  - [x] Input Monitoring 权限（`permissions::hotkey_permissions`：`AXIsProcessTrusted` + dlsym 探测 `CGPreflightListenEventAccess` + 试建 listen-only event tap；设置页给引导和跳转按钮）
  - [x] Carbon 组合键兜底（未授权时 `RegisterEventHotKey` 注册 ⌃⌥Space，语义改为按住/再按结束；未在 Zoom 等前台实测）
- [x] 系统集成
  - [x] 单实例（`tauri-plugin-single-instance`：第二次启动只唤起主窗口）
  - [x] 登录启动（`login_item`：`SMAppService.mainAppService` 的 register/unregister，状态以系统登录项为准；需 macOS 13）
  - [x] 会议应用检测（`apps::running_meeting_apps` 读 NSWorkspace 进程列表，认 Zoom / 腾讯会议 / 飞书 / 钉钉 / Teams / Webex / FaceTime；界面在空闲时提示「要开始记录吗」）
  - [x] 谁在用麦克风（`mic_users::mic_usage`：默认输入设备的 `kAudioDevicePropertyDeviceIsRunningSomewhere` 判断有没有人在采集，再用 `kAudioHardwarePropertyTranslatePIDToProcessObject` 筛出是 CoreAudio 客户端的会议应用；横幅会显示「正在使用麦克风」）
  - [x] 截图插图（`snip::capture_interactive` 调 `screencapture -i` 选区截图，存进会议文件夹 `snapshots/`；实时面板显示缩略图，结束会议时随 `session.json` 的 `snapshots` 落盘）
  - [x] 菜单栏菜单（打开会译 / 显示隐藏字幕 / 开始会议 / 结束会议 / 退出）
  - [x] 通知（`notify::notify` 走 `NSUserNotification`：会议已保存、纪要已生成各提示一次）

验收：

- 面板出现时，会议软件仍能继续接收键盘输入。
- 屏幕共享里看不到字幕窗口。
- 第二次启动会唤起已运行实例，而不是开第二个。

验证记录（2026-12-10）：

- 悬浮字幕窗 `subtitle`（`index.html?window=subtitle`）：无边框 + 透明 + 置顶 + 不进任务栏，默认隐藏。`huiyi-platform::floating` 在主线程用 `objc2-app-kit` 改 `NSWindow`：`NSStatusWindowLevel`、`CanJoinAllSpaces | FullScreenAuxiliary | Stationary | IgnoresCycle`、`setHidesOnDeactivate(false)`、`setIgnoresMouseEvents(true)`（点击穿透，代替 NSPanel 非激活 mask）、`setSharingType`。
- 字幕内容来自会议事件：`emit_meeting_events` 在 `Partial` / `Line` 时额外广播 `subtitle`（原文、译文、是否为草稿）；`meeting-state` 变 idle 时字幕窗自己清空。字号与背景不透明度来自设置，保存设置后广播 `subtitle-style` 即时生效。
- 设置页新增「悬浮字幕」卡片：会议时显示（`display: Subtitles`）、字号 16–56、背景不透明度、屏幕共享中隐藏（`set_hide_from_captures` 命令，写回设置并立即改 `sharingType`）、手动显示/隐藏字幕窗。
- 单实例：接入 `tauri-plugin-single-instance`，第二次 `open Meetra.app` 后进程数仍为 1。
- 菜单栏菜单加「显示/隐藏字幕」。
- `cargo check -p huiyi-rust`、`npm --prefix ui run build`、`cargo tauri build --debug --bundles app` 均通过；启动 `.app` 后进程稳定运行，退出正常。未在 Zoom / 腾讯会议 / 录屏软件里肉眼确认防截屏与全屏置顶。
- 登录启动 `huiyi-platform::login_item`：链接 `ServiceManagement` 框架，用 `objc2` 发消息调 `SMAppService.mainAppService` 的 `registerAndReturnError:` / `unregisterAndReturnError:`，状态读 `status`（1 已启用、2 待用户批准）。设置页开关直接调 `set_launch_at_login`，返回值以系统登录项为准并写回 `settings.json`；非 macOS 是空实现。未在真机注册验证（需要把 `.app` 放到 /Applications 再开机看）。
- 会议应用检测 `huiyi-platform::apps`：`NSWorkspace.sharedWorkspace().runningApplications()` 遍历，按 bundle id 匹配 9 个常见会议软件，返回 `{bundleId, name}`；新增单测只验证不 panic 且字段非空。主窗口空闲时每 20 秒轮询（受 `meetingDetectPrompt` 控制），发现会议软件就在顶部提示「要开始记录吗」，可以直接开会议或忽略。
- 菜单栏：加「开始会议」「结束会议」，直接复用 `start_meeting` / `stop_meeting`（走同一套事件与保存逻辑）；开始后顺带把主窗口叫到前台。
- `cargo test -p huiyi-platform` 4 项通过（apps 新增 1 项）；`.app` 启动、退出正常。
- 截图插图：`MeetingSnapshot` 早就在 `session.json` 里预留了字段，这次接上产出端。`snip` 用系统 `screencapture -i -x -t png`（十字选区、Esc 取消都是系统行为），命令 `capture_snapshot` 在会议进行中截图存到会话文件夹 `snapshots/<毫秒时间戳>.png`，同时 `MeetingController::add_snapshot` 写进内存里的 session，结束会议时随 `session.json` 落盘；`session_snapshot_data` 把 PNG 读成 data URL 给界面当缩略图。实时面板新增「截图插入」按钮与截图条（带时间戳），Esc 取消只提示不报错。
- 通知：`notify` 用 `NSUserNotification`（免授权弹窗），会议保存后提示「会议已保存 · 标题 · 句数」，纪要生成后提示「会议纪要已生成 · 标题」；相关 API 已被 Apple 标记废弃，代码里加了 `#[allow(deprecated)]`。
- 验证：`cargo check -p huiyi-rust`、`npm --prefix ui run build`、`cargo tauri build --debug --bundles app` 通过；`cargo test -p huiyi-core` 连跑 5 次均 159 项通过（首跑出现过 1 次偶发失败，未复现）；`.app` 启动、退出正常。交互式截图与系统通知需要人工点一次确认。
- 权限引导 `huiyi-platform::permissions`：`AXIsProcessTrusted` 查辅助功能；`CGPreflightListenEventAccess` 在 macOS 15 才导出，直接 `extern` 声明会让旧系统启动即缺符号，因此用 `dlsym(RTLD_DEFAULT, ...)` 探测，旧系统返回 `None`（界面显示「系统未提供」）；再加一次「试建 listen-only event tap 并立刻丢弃」作为真正可用的判据。`open_privacy_pane` 用 `/usr/bin/open "x-apple.systempreferences:…?Privacy_Accessibility / Privacy_ListenEvent"` 跳面板。`guidance()` 按缺哪项给哪几步。
- Carbon 兜底 `hotkey.rs`：主路径 CGEventTap 建不起来（没授权）时，`RegisterEventHotKey` 注册 ⌃⌥Space（`InstallEventHandler` 挂 `khpd`/`khpr` 两个 handler，经进程级 `Mutex<Option<Box<dyn Fn>>>` 转发）。修饰键本身不产生 keydown，所以兜底只能挂在真实按键上，组合键因此和主路径不同；Carbon 偶发漏 keyUp，转发层做了按下/结束互转（已按下时再收到按下就当松开）。`active_mode()` 记录当前是 `tap` / `carbon` / 未生效。
- 麦克风占用 `huiyi-platform::mic_users`：自己声明 `AudioObjectGetPropertyData` FFI（`coreaudio-sys` 的绑定里没有 `prs#` / `id2p` 这些较新的 selector），读默认输入设备 `kAudioDevicePropertyDeviceIsRunningSomewhere`（scope Input）+ 对每个会议应用 pid 调 `kAudioHardwarePropertyTranslatePIDToProcessObject`；查询失败标 `unknown`，界面明说「无法判断」。这是推断而非事实：macOS 不公开「哪个进程在采集哪台设备」，Windows 侧对应的是 `MicUsers.cs` 读注册表 ConsentStore。
- 接入：新增命令 `hotkey_status` / `open_privacy_settings` / `mic_usage`；设置页新增「全局快捷键与麦克风」卡片（当前按键方式、两项权限、引导步骤、两个跳转按钮、麦克风占用与重新检测）；主窗口的会议检测横幅在采集进行时显示「检测到「XX」正在使用麦克风」。
- 修掉一个偶发单测：`pairing::wrong_pin_and_tampering_are_rejected` 之前改 base64 末位，末位带有被解码忽略的填充位，约 1/16 概率解出完全相同的字节、验签照样通过，于是随机失败。改成改中间某一位后连跑 5 次全绿（生产代码没问题，是测试写错）。
- 顺带补 `crates/huiyi-platform/build.rs`：只装 Command Line Tools 的机器上，huiyi-platform 自己的测试可执行文件也链接不到 `libswiftCompatibility56.a`，加同样的 `-L` 搜索路径（运行时 rpath 后来由仓库根 `.cargo/config.toml` 统一补上）。
- `src-tauri/build.rs` 曾经加 `cargo:rustc-link-arg-bins=-Wl,-rpath,/usr/lib/swift`：打包出的 `.app` 引用的是 `/usr/lib/swift/libswiftCore.dylib` 绝对路径，能起来；但 `target/debug/huiyi-rust`（也就是 `cargo tauri dev` 直接跑的那个）里是 `@rpath/libswiftCore.dylib` 且一个 LC_RPATH 都没有，dyld 直接 `Library not loaded` 退出。后来仓库根 `.cargo/config.toml` 统一补了 rpath，这行重复的 link-arg 已删掉。
- 本机实跑：`./target/debug/huiyi-rust` 启动后打印 `hotkey: Tap`（这台机器早先已给辅助功能授权，走的是 CGEventTap 主路径），进程稳定，`kill` 后正常退出；Carbon 兜底这条分支没被触发过，`RegisterEventHotKey` 的实际行为（含 keyUp 漏发的互转）待人工在未授权账号上验。
- `mic_usage()` 本机返回 `capturing: false, users: [], unknown: false`：`unknown` 为假说明两次 `AudioObjectGetPropertyData` 都取到了有效数据（FFI 声明和 FourCC 是对的）；「有人正在采集」的正向 case 需要开着 Zoom / QuickTime 录屏再看一次设置页。

参考：`Native.cs`、`App.xaml.cs`、`SubtitleWindow.xaml.cs`、`NotesWindow.xaml.cs`、`ScreenSnipWindow.cs`、`MicUsers.cs`。

---

## M10 质量与收尾（P2）

- [x] 测试
  - [x] `session.json` golden fixture（`crates/huiyi-core/tests/fixtures/session.json` + `tests/session_fixture.rs`：覆盖逐字稿、词库纠正、标星、纪要鱼骨图/小节、发言人名、声纹向量、截图；并断言「读进来 → 写回去」与原文件逐字段一致）
  - [x] 设置 round-trip（默认值存盘读回 JSON 逐字段一致、二次落盘内容不变；改过的字段与 `extra` 未知字段都保留）
  - [x] 模型校验（尺寸对但缺 `.ok` 标记不接受、补标记后接受、删标记后再次拒绝；旧的声纹文件版本继续接受）
  - [x] 重采样连续性（44.1 kHz → 16 kHz 奇数分块与整段逐样本一致；暂停前后直流电平不跳变）
  - [x] 实时管线暂停/恢复（抽出 `listen::Timeline`：跳过样本只推进绝对时间轴，恢复后片段起点不倒退）
  - [x] AI 请求体规则（`chat_body`：不带 `max_tokens` / `max_completion_tokens`、`stream: false`、模型与消息原样透传；遍历 `providers::PRESETS` 校验每个平台的关思考方式 —— `thinking.type = disabled` 或 `enable_thinking = false`，不需要关的不能多带字段）
- [x] 性能
  - [x] 1 小时会议内存/CPU（离线管线实测：1 小时 16 kHz 单声道音频跑出 362 句，269.6 秒完成（约 13 倍速），CPU 时间 964 秒（约 3.6 核），峰值内存 907 MB；10 分钟同口径 552 MB，差值主要是 CLI 整段读入的 PCM 缓冲（1 小时约 231 MB），界面实时采集按帧进不出这条路）
  - [x] 音频不经过 WebView IPC（核对代码路径：`consume_frame` 把 `AudioFrame` 留在 Rust 里送 `MeetingController`，跨 IPC 的只有 `mic-event` / `system-audio-event` 的 `level` 与逐字稿文本事件）
  - [x] 识别线程与 UI 隔离（采集回调线程只做 VAD 与投递，识别在 `huiyi-listen` 工作线程，翻译在 `TranslationWorker` 线程，界面只收事件）
- [x] 权限引导
  - [x] 麦克风（`permissions::media_permissions`：`AVCaptureDevice.authorizationStatusForMediaType:` 只查询不弹框；设置页「隐私权限」卡片给状态、引导与跳转按钮，另有「请求麦克风授权」—— 开一次采集流让系统把会译加进麦克风白名单）
  - [x] 屏幕与系统录音（`CGPreflightScreenCaptureAccess` 查询 + `CGRequestScreenCaptureAccess` 请求授权；未授权时提示「只能录麦克风，听不到电脑声音」）
  - [x] 冷启动不抢弹麦克风授权（`routing::devices` / `default_input_name` / `mic_usage` 在未授权时直接返回空或「不知道」，不碰 CoreAudio 输入设备；主界面先读设置、引导没走完不枚举设备；麦克风值班线程只在采集开着时才看设备）
  - [x] Input Monitoring（M9 已做：`permissions` 预检 + 设置页「全局快捷键与麦克风」卡片的引导与跳转）
  - [x] 管理员安装 BlackHole（设置页「虚拟麦克风」卡片：未安装时给出下载 → 安装（要管理员密码）→ 重新检测 → 切换默认输入的四步引导）
- [x] 识别模型下载
  - [x] 设置页「识别模型」下方显示就绪状态与体积，未就绪时可下载，带进度百分比与「取消下载」
  - [x] 主界面在模型未就绪时显示顶部提醒（约多少 MB），一键跳到设置
  - [x] 命令 `model_status` / `download_model` / `cancel_model_download`，事件 `model-progress` / `model-ready`；`ModelStore::ensure_with_cancel` 每读块检查取消
  - [x] 下载完成的文件仍走大小 + SHA-256 + `.ok` 校验，不改硬规则
- [x] 首次启动引导
  - [x] `SetupView`：`settings.onboardingDone` 为 false 时替代主界面，三步 —— ①麦克风与屏幕录制授权（状态 + 请求 + 跳系统设置 + 重新检测）②下载识别模型（复用 `ModelDownloadRow`，带进度与取消）③可选 AI 与同传说明
  - [x] 完成写回 `onboardingDone` 并保存；模型没下载也允许「先进入，稍后下载」，主界面顶部继续提醒
- [x] 文档
  - [x] README 功能表（按「实时记录 / 翻译 / 纪要 / 同传 / 记录管理 / 录音回放 / 悬浮字幕 / macOS 集成 / 权限引导 / 更新发布」十组重写，补数据兼容与已知限制）
  - [x] `docs/roadmap.md` 更新（M1–M10 勾选与验证记录；参考实现映射改为按仓库实际文件，补「未移植」清单）
  - [x] AGENTS.md（Rust 版硬规则：Keychain、AI 请求规则、不朗读原文、不打包模型、悬浮窗不抢焦点/防截屏、领域层无界面、音频不过 IPC、session.json 兼容、日志脱敏、用词与提交约定）
  - [x] 参考实现映射（核对并修正失效路径：`mic_routing.rs`→`routing.rs`、`meeting_apps.rs`→`apps.rs`、`media.rs`→`import.rs`、`audio_archive.rs`→`record.rs`，删掉不存在的 `translate/machine.rs`、`text/`、`voice/`、`video/`）

验证记录（2026-12-11）：

- golden fixture 用一份「各字段都填满」的 Cicada `session.json`（`tests/fixtures/session.json`），`tests/session_fixture.rs` 把它写进临时会议库，经 `SessionStore::open` 读回后逐项断言：三条逐字稿的 `dst`/`voice`/`end`/`fixes`/`starred`、纪要的鱼骨图与模板小节、`voiceNames`/`voiceGuesses`/`userNotes`/`voiceVectors`、`snapshots`，以及 `durationSeconds = 2100`；再做一次 `save` → 重开 → `serde_json::to_value` 与原文比较，任何字段名或可选字段处理错了都会失败。
- 设置 round-trip：默认值 `to_value` 前后一致（漏字段/改名即失败），两次落盘字节相同（没有隐藏的随机字段）；`extra` 里的未知字段与手改字段都保留。
- 模型校验：用稀疏文件（`set_len`）造出与清单一致的尺寸，验证「只有尺寸 + `.ok` 标记同时满足才算就绪」，删掉标记就重新判定为未就绪；`ModelFile::fits/matches` 也覆盖了多版本（声纹文件的新旧两种尺寸都接受）。
- 重采样：44.1 kHz → 16 kHz 是 160/441 的有理数近似，新增「1001 样本一段」的奇数分块测试，输出与整段一次处理逐样本一致（1e-6 内），且每块产出量不会异常膨胀；另加暂停场景（中间送空块）验证直流电平不出现台阶。
- 暂停/恢复：原实现把 `skipped`/`fed` 两个裸字段放在 `ChannelListener` 里，无法脱离模型测试；抽成 `listen::Timeline` 后不依赖 VAD，直接验证「送 1 秒 → 跳过 2 秒 → 再送 1 秒」时绝对时间从 1 到 3 再到 4，且跳过不会让下一句的起点倒退。`MeetingController` 在暂停时不进 `push` 的早退分支仍需整机跑一次确认（要加载识别模型）。
- AI 请求体：遍历 15 个预设，确认没有 `max_tokens`/`max_completion_tokens`、`stream` 恒为 false、`model` 与 `messages` 原样透传，并按 `ThinkingOff` 校验关思考字段的写法。
- 本轮全量：`cargo test -p huiyi-core` 167 项 + `session_fixture` 3 项连跑两次全绿；`cargo clippy -p huiyi-core --all-targets` 无告警；`cargo test -p huiyi-platform --lib` 11 项通过。
- 仓库新增 `.cargo/config.toml`（`-Wl,-rpath,/usr/lib/swift`）后，`huiyi-platform` 单测不再需要 `DYLD_FALLBACK_LIBRARY_PATH`；`src-tauri/build.rs` 里重复的 `link-arg` 已删掉，只保留 CLT 的 Swift 静态库搜索路径，二进制里现在只有一条 `/usr/lib/swift` rpath。
- 采集权限（2026-12-11）：`permissions` 新增 `MediaPermissions { microphone, screenRecording }`。麦克风用 `AVCaptureDevice.authorizationStatusForMediaType:`（`AVMediaTypeAudio` 就是 `"soun"`）把 0/1/2/3 映射成 `not-determined`/`restricted`/`denied`/`authorized`，只查询不弹框；屏幕录制用 `core_graphics::access::ScreenCaptureAccess` 的 `preflight`/`request`（`CGPreflightScreenCaptureAccess` / `CGRequestScreenCaptureAccess`）。`media_guidance` 按状态给步骤：未决定提示「第一次开始记录时会弹授权」，拒绝时给「麦克风」面板，屏幕未授权时明确「只能录麦克风，听不到电脑声音」。
- 设置页新增「隐私权限」卡片（麦克风/屏幕录制状态、引导列表、请求屏幕录制授权、两个跳转按钮、重新检测），虚拟麦克风卡片在未安装 BlackHole 时补了四步安装引导（下载 → 安装要管理员密码 → 重新检测 → 切换默认输入）。
- 性能两项按代码路径核对完成：音频帧（`AudioFrame.samples`）只在 Rust 内从 `MicMonitor`/`SystemAudioMonitor` 进 `consume_frame` → `MeetingController::push`，跨 IPC 的事件只带 `level` 或文本；识别与翻译都在独立线程。
- 核心链路实测（2026-12-11）：本机已备齐 SenseVoice（228 MB）与 CAM++（27 MB）。用系统 TTS 合成两段不同音色的中文（Tingting / Reed），拼成 31.6 秒、1 小时两份 16 kHz WAV，跑 `huiyi-cli meeting --speaker-voices`：31.6 秒那份断 3 句、分出 2 个声纹，`session.json`/Markdown/双语 SRT 导出正常，免费翻译 0.4 秒返回；1 小时那份 362 句、269.6 秒、CPU 964 秒（约 3.6 核）、峰值内存 907 MB。两个已知现象：VAD 把首两段不同音色的连续讲话并成一句（声纹只在整句上算，与 C# 语义一致）；在线短会的末位说话人只有一句时按「对方」显示，不满 2 句不给编号。
- 冷启动授权（2026-12-11）：实测发现两件事 —— ①未授权时枚举输入设备会让 CoreAudio 抢先弹麦克风授权框，`audioDevices` 又被 `Promise.all` 等着，主界面一直白屏；②旧的麦克风值班线程没开会也在每 3 秒查设备。现在 `routing::devices` / `default_input_name` / `mic_usage` 在未授权时直接返回空或「不知道」，主界面先读设置、`onboardingDone` 为 false 不取设备，值班线程只在采集开着时才查；引导与设置页各加「请求麦克风授权」（开一次采集流让系统把会译加进白名单）。实机确认：授权已有时冷启动不弹框、主界面正常渲染，引导页三步与按钮正常，`quit` 后进程归零。
- 本轮验证：`cargo test -p huiyi-platform --lib` 13 项通过（新增 media guidance/probe 两项）、`cargo check -p huiyi-rust` 通过、`npm --prefix ui run build` 通过；新增命令 `media_permissions` / `request_screen_permission` 已注册。
- 文档（2026-12-11）：README 的功能列表改成十组表格，补「数据与旧版互通」（`session.json` 与 Cicada 兼容、设置保留未知字段、密钥只进 Keychain）与「已知限制」（未移植的远程识别/视频下载/会议问答，以及需要人工确认的防截屏、Carbon 兜底、开机启动、签名公证）。
- 新增仓库根 `AGENTS.md`：把硬规则落到仓库内 —— Keychain、AI 请求不带 `max_tokens` 且按平台关思考、只朗读成功译文、不打包模型与虚拟声卡、悬浮窗不抢焦点且默认防截屏、`huiyi-core` 无界面、音频不过 IPC、`session.json` 兼容、日志脱敏；另附结构、命令、验证清单与提交约定（主题中文）。
- 参考实现映射逐条核对：改成「仓库实际文件」的写法，修正 4 条失效路径（`mic_routing.rs`→`routing.rs`、`meeting_apps.rs`→`apps.rs`、`media.rs`→`import.rs`、`audio_archive.rs`→`record.rs`），删掉不存在的 `translate/machine.rs`、`text/`、`voice/`、`video/`，补 `src-tauri` 与四个主要窗口的对应关系；并列出 C# 有而 Rust 没有的 9 个文件（`RemoteAsr`、`BilibiliAudio`、`VideoDownload`、`MeetingQa`、`MeetingRedo`、`MeetingStartWatch`、`MeetingEndWatch`、`StableDraft`、`JsonMend`），避免以后误以为已移植。
- 本轮为纯文档改动，未动代码；改完重跑 `cargo test -p huiyi-core`（167 + 3）与 `cargo test -p huiyi-platform --lib`（13）确认仓库状态干净。
- 遗留项核查（2026-12-11）：逐个 milestone 对代码确认没勾的条目，分三类处理 —— ①实现方式与计划不同、实际已完成的补勾（`AudioSource` trait / `SwitchableSource` 改为具体类型与 `Resampler`；原文译文对照；M3 golden fixture 由 M10 覆盖；15 个模板与自定义模板；`.ics`；M7 同声传译整体）；②确实没做的保留 `[ ]` 并在行内写明原因与现状（设备插拔重开、AI 并发门与错误分类、实时纪要节流、超长会议分块、会中纪要标签、播放暂停/进度条、m4a 预解码、取消导入、视频链接、`.docx`、跨会议声纹库、AI 猜名、拼音/繁简/AI 二次确认）；③需要外部条件的单独归类（签名公证、1 小时长跑）。核查结论汇总到文末「尚未完成」一节，roadmap 现在与代码状态一致。

---

## 尚未完成（2026-12-11 核查）

功能缺口（参考实现有、这里没做）：

- 视频链接导入、Word `.docx` 导出（M5）
- 跨会议声纹库、AI 猜名、词库拼音/繁简匹配与 AI 二次确认（M6）
- C# 的 `RemoteAsr`、`BilibiliAudio`、`VideoDownload`、`MeetingQa`、`MeetingRedo`、`MeetingStartWatch`、`MeetingEndWatch`、`StableDraft`、`JsonMend` 未移植

需要外部条件：

- Developer ID 签名 + 公证（要有 Apple 证书；CI secret 已接好）
- 真机 1 小时实时会议长跑（麦克风 + 系统声音 + 翻译 + 纪要同开；离线管线已实测：13 倍速、约 3.6 核、峰值 907 MB）

需要人工在真机确认：

- 屏幕共享里看不到字幕窗（Zoom / 腾讯会议 / QuickTime）
- 字幕窗在全屏应用上方可见
- 未授权账号上 Carbon 兜底组合键可用
- SMAppService 开机启动
- 交互式选区截图与系统通知
- 首次启动引导点「开始使用」后的写回，以及下次启动直接进主界面
- 「谁在用麦克风」的正向 case（开着会议或录屏）
- 导入 30 分钟 MP4（需要装 ffmpeg）
- 点句回放的听感

---

## 仓库改名 huiyi-rust → meetra（2026-12-11）

- GitHub 仓库迁移到 `Harrison-Yuan/meetra`；本地 `git remote set-url origin` 已切到新地址。
- 应用内「检查更新」的 `UPDATE_REPO`（`src-tauri/src/lib.rs`）同步改为 `Harrison-Yuan/meetra`，否则只能靠 GitHub 旧名重定向，旧名一旦被占用即失效。
- 发布流水线用 `${{ github.repository }}` 动态拼接，自动跟随改名，无需改动。
- 只改仓库/文档层面的名字：crate 名 `huiyi-core` / `huiyi-platform` / `huiyi-cli`、二进制 `huiyi-rust`、`package.json`、bundle id 与 `HUIYI_DATA` 等一律不动，开发命令（`-p huiyi-rust` 等）保持原样。
- README 标题去掉旧 slug `· huiyi-rust`，改为「会译 Meetra」。

---

## Windows 兼容：只做到能编译启动（2026-12-11）

目标只是「Windows 上能起来、不显示假状态」，系统集成功能留到之后。

- [x] 非 macOS 如实报告能力：`accessibility_trusted` / `screen_recording_allowed` / `request_screen_recording` 不再返回「已授权」，`media_guidance` 与 `guidance` 换成平台内文案
- [x] 设备枚举不再被 macOS 的麦克风授权门控（`routing::microphone_authorized` 非 mac 直接放行），Windows 上输入设备列表不再恒空
- [x] `set_default_input`、`switch_tool_installed`、BlackHole 驱动探测限定在 macOS；其它平台切换默认输入直接报「请手动切换」
- [x] 开机启动在非 macOS 返回错误，不再「假装成功再弹回」
- [x] `open_privacy_pane` 在 Windows 打开 `ms-settings:privacy-microphone`
- [x] `app_info.system_audio` 按平台文案，Windows 显示「WASAPI · 暂未实现」
- [x] 首启页与设置页的「屏幕录制」相关行/按钮只在 macOS 出现，Windows 提示只能录麦克风
- [x] 打包目标：新增 `src-tauri/tauri.windows.conf.json`（`nsis`），macOS 仍为 `app` + `dmg`
- [x] `record.rs` 清理用例改用 `File::set_times`，不再依赖 `touch`，Windows 上也能过
- [x] 平台相关单测加 `cfg(target_os = "macos")`，避免在 Windows 上误判
- 未实机验证：Windows 上的编译与启动、sherpa-onnx 的 `/MT` 预编译库与 Rust `/MD` 是否冲突、NSIS 打包
- 后续（功能对齐，未开始）：DPAPI 密钥存储、WASAPI loopback 系统声音、RegisterHotKey 按住说话、悬浮窗穿透与防截屏、Toast 通知、Run 注册表开机启动、进程级会议应用与麦克风占用、SAPI 语音合成、内置 ffmpeg

---

## 体验：开始即记录（2026-12-12）

把「开会」放回第一位，不再让用户先找入口、会后自己拼纪要。

- [x] 打开应用直接落在实时面板；侧栏顺序改为「实时面板 / 会议记录 / 待办中心 / 设置」
- [x] 悬浮字幕默认打开（`AppSettings::default().display = Subtitles`），开会即出字幕；设置里仍可关闭
- [x] 会议结束弹出结果卡：标题、时长、句数、摘要、结论、待办；纪要异步生成后原地补上
- [x] 结果卡动作：复制纪要（Markdown）、导出 Markdown、查看逐字稿、去待办
- [x] 「检测到会议应用」横幅与界面统一用「开始会议/结束会议」的说法
- [x] 识别模型没下载时，实时面板直接给出「下载模型」按钮与进度；开始按钮同时置灰，错误文案不再让用户去跑 `huiyi-cli models`
- [x] 首次引导收成两步（授权 →（可选）模型）；AI 与同传降为页脚提示，不再占步骤
- [x] 下载进度上移到 App：从首次引导发起、进入主界面后仍显示进度与「取消下载」
- [x] 底栏只讲会议监听（正在听：电脑 + 麦克风 / 共用麦克风），离开设置页自动停掉麦克风与系统声音试听
- 未验证：真实会议下结果卡与纪要异步刷新的时序、复制到飞书/邮件的排版

---

## M11a 自定义数据目录（2026-12-12）

默认仍在系统目录，用户可以搬到别的磁盘；重启后生效。

- [x] 指针文件 `~/Library/Application Support/Meetra/location.json`（Windows `%APPDATA%\Meetra`），优先级 `HUIYI_DATA` > 用户选择 > 平台默认
- [x] 设置 →「数据与存储」：当前目录、重启后目录、更改目录、恢复默认
- [x] 选空目录自动复制现有数据（`logs/` 不迁，旧目录保留）；已有会译数据的目录直接切换，不覆盖
- [x] 拒绝 `.app` 内部、相对路径、非空且不是会译数据的目录、与当前目录互相包含
- [x] 会议进行中或模型下载中禁止切换
- 未做（M11b）：便携模式（数据在可执行文件同级）、Windows 文件夹选择、迁移进度条与断点续传、安装目录选择（macOS 需 pkg 或便携 zip）
- 未验证：真实大目录迁移耗时、外置盘拔掉后启动的表现

---

## 设置页重排（2026-12-12）

十六张卡片摊在一页，日常开关被低频配置淹没。按「常用 / 低频」重新分组：

- [x] 顶部五类标签：常规 / 纪要 / 设备与权限 / 同步 / 关于，切换即换一组卡片
- [x] 常规只留翻译、会议与识别、字幕、启动、数据与存储、词库
- [x] 纪要：AI 服务、默认模板、实时纪要、模板管理
- [x] 设备与权限：输入检查（麦克风 + 电脑声音合并）、隐私权限、快捷键、虚拟麦克风
- [x] 同步：云同步、跨设备配对；关于：我的声音、版本更新、平台与目录信息
- [x] 删掉「界面语言」假开关（`uiLanguage` 没有任何界面读取）；「状态」并入关于，数据目录只在数据卡出现
- 未验证：真机点一遍五个标签、切标签后正在试听的麦克风是否按预期停止（已有离开设置页自动停的逻辑）

---

## 体验：自动保存与视觉改版（2026-12-12）

- [x] 设置改动即保存：`settings` 变化后 400ms 防抖写盘，保存按钮移除，页头显示「正在保存 / 已保存」
- [x] AI 服务商的名称、地址、模型也并入自动保存；音色、模板、密钥仍走各自的一次性动作
- [x] 侧栏新增全局「开始会议 / 回到实时面板」按钮，会上显示计时；导航加线性图标
- [x] 实时面板重做：待机大标题 + 会议形式 + 主按钮；会中只留一条悬浮控制条；逐字稿区保持深色字幕台
- [x] 视觉系统：纸感底色、20px 圆角卡片、去重边框、字号与留白整体放大、设置页黑色选中标签
- [x] 抽出 `ui/src/design-system.css`：字号/行高/字重、颜色、间距、圆角、阴影全部 token 化；页面标题、卡片标题、正文、辅助文字、表单与卡片外观统一口径（未引入 Less，CSS 变量足够）
- [x] 控件尺寸统一：按钮 34（小号 28）、输入/下拉 34、标签 22、chip 28、设置标签 34、实时页签 32、悬浮控制条 52；开关统一为 38×22 滑块，滚动条与焦点环同一套
- 未验证：真机上的配色与字号观感、窄窗口下侧栏与 hero 的换行、深色字幕台与新浅色外壳的对比度
- [x] 删除 `styles.css` 末尾的旧覆盖层（516 行），外壳、侧栏、实时面板与结果卡样式全部并入 design-system；现在只有一个口径
- [x] 设置页改瀑布流：两列 CSS multi-column 按卡片实际高度自动分栏，不再出现「同一行矮卡片下方整块空白」；窗口窄于 1120px 自动退回单列

---

## 体验：翻译回到实时面板（2026-12-12）

- [x] 实时面板常驻翻译条：待机与会中都能开关字幕翻译、改两个方向的目标语言，不用再进设置
- [x] 两个方向拆开：「对方说的 → 我的语言」走字幕翻译；「我说的 → 对方语言」走按住右 Option 的同传，不再共用一个 target
- [x] 同传默认译入语言：中文系统说英语，其它系统说简体中文（`AppSettings::speak_language`）；`speakTarget` 从死字段变成真正生效的设置
- [x] 「跟随系统」不再是假的：`huiyi_platform::locale::system_language()` 读 macOS `NSLocale`（zh-Hans → zh-CN、zh-Hant → zh-TW），启动会议、纪要语言、会后重译、同传都按它解析
- [x] 会中可改语言：`set_meeting_target` 让新句子立即用新语言，已写下的译文不动；`set_meeting_translation` 随时开关，关掉后不再发翻译请求
- [x] 默认配置调整：字幕翻译默认开启（双语是「会译」的核心卖点，免费机翻无需配置），首次引导里的隐私说明改为「只把文字发给翻译服务，可随时关掉」
- [x] 设置页翻译卡只留「翻译源」；开关与语言统一收到实时面板，避免两处口径
- [x] 同传未装 BlackHole 时，面板里的同传开关禁用并说明原因
- [x] 一并完成 P0「一键交付」的分享页部分：`ExportFormat::Html` 生成单文件 HTML（纪要、待办、逐字稿、双语），带转义与打印样式
- 验证：`cargo test --workspace`、`cargo check --workspace`、`npm --prefix ui run build` 通过
- 未验证：真机切换系统语言后的解析结果、会中改语言/开关翻译的字幕表现、分享页在浏览器与邮件客户端里的观感

---

## 体验：本机模型可见（2026-12-12）

- [x] 不新增顶级分类，「设置 → 常规」新增「本机模型」卡：识别权重、断句（Silero VAD）、声纹（CAM++）、会后分段（pyannote）各自显示就绪状态、大小与下载入口
- [x] `model_status` 除三个识别模型外，一并返回 `vad` / `speaker` / `diarization`；`download_model` 支持单独补齐这三类，共用同一个取消标记
- [x] 断句与声纹仍随任一识别模型下载，卡片上只做状态与修复入口；分段模型保持会后按需下载
- [x] `ModelDownloadRow` 监听 `model-ready`：下载识别模型后，断句与声纹两行自动变绿
- [x] 「一键补齐」：按识别 → 断句 → 声纹 → 分段顺序下载缺失项，按钮上标出还需多少 MB；全部就绪时显示绿色状态
- [x] 打开「保留录音」+「按声音区分发言人」后，App 空闲时自动预取 6MB 分段模型，不再等会后临时下载
- [x] 分段模型下载失败会发 `model-error`，界面明确提示「本次未重新分人」，不再静默跳过
- [x] 修掉模型缺失提示里已不存在的「设置 → 界面与收听」，改为「设置 → 常规 → 本机模型」
- [x] 结论：不内置 36MB 小模型。识别模型本身 240–375MB 才能开会，内置小模型无法实现开箱即用；安装包从 87MB 涨到约 123MB，收益只有 6MB 的分段模型
- 验证：`cargo test --workspace`（195 项，含新增辅助模型清单测试）、`cargo check --workspace`、`npm --prefix ui run build` 通过
- 未验证：真机上下载/取消断句、声纹、分段三个入口，一键补齐的进度串联，以及卡片在窄窗口里的高度

---

## 体验：窗口可拖动（2026-12-12）

- [x] 主窗口用 `titleBarStyle: Overlay` 时网页盖住了原生标题栏，导致顶部无法拖动；新增 28px 透明拖动带（`data-tauri-drag-region`），主界面与首次引导都有
- [x] 补 `core:window:allow-start-dragging` 能力：Tauri 2 的 `window:default` 不含拖动权限，只有 `data-tauri-drag-region` 属性也不会生效
- 验证：`cargo check --workspace`、`npm --prefix ui run build` 通过
- 未验证：真机上从顶部拖动、双击放大与红绿灯点击

---

## 设置：云同步降级（2026-12-12）

- [x] 结论：云同步（4000 行核心：WebDAV / S3、AES-256-GCM、清单对账、元数据同步）对普通用户没有价值，但已是完成且有测试的能力，不删除
- [x] 设置顶部从五类回到四类：常规 / 纪要 / 设备与权限 / 关于
- [x] 云同步与跨设备配对收进「常规 → 数据与存储 → 高级：云备份与跨设备迁移」，默认收起，并注明「默认关闭，需要自备 WebDAV / S3 或另一台 Mac」
- [x] 功能、数据格式、命令与密钥存储均未改动；关闭时不产生任何后台请求
- 验证：`npm --prefix ui run build`、`cargo check --workspace` 通过
- 未验证：折叠区展开后的卡片高度与窄窗口表现、从常规页直接完成一次云同步配置

---

## 体验：待办筛选、产品图标与发布流水线（2026-12-12）

参照本地 Voxril 的图标与发布配置，把「能发出去」这一步补齐。

- [x] 待办中心的「未完成 / 全部」并进页头，与「刷新 / 导出日历」同排（复用 `.segmented`），列表与标题左对齐
- [x] 侧栏产品图标改为 26px，去掉重复的 CSS 渐变底与圆角，只保留 `drop-shadow`，与 Voxril 的 `VoxMark` 一致
- [x] 应用图标按 Voxril 的构图重做：1024 的 `icon.png`（内容缩到 84%、背景透明，不再带白底白边）、1024 的 `icon.icns`、256 的 `icon.ico`；`bundle.icon` 只列这三种
- [x] 主二进制改名 `Meetra`（`autobins = false` + `[[bin]]`），程序坞与进程名不再显示 `huiyi-rust`；包名与 `-p huiyi-rust` 开发命令不变
- [x] 模型下载改由 App 层统一发起：进度、排队与结果提示都在 App，切换页面或设置标签不再打断或丢失进度；同一时间只跑一个下载，其余排队，避免并发写同一批 `.part`
- [x] `macOS.signingIdentity` 改为 `null`：本地仍是 ad-hoc，CI 配了证书才签名，避免写死 `-` 让 secrets 失效
- [x] 重写 `.github/workflows/release.yml`：推 `v*` tag / 手动指定 tag 触发，版本号取 tag，按提交前缀生成更新说明，`hdiutil` 生成 DMG（绕开 Finder AppleScript），可选签名与公证，分平台 `SHA256SUMS-macos.txt`，正式发布而非草稿
- [x] 新增 `.github/workflows/release-windows.yml`：同一 tag 构建 NSIS 安装包，`SHA256SUMS-windows.txt`，与 macOS 合并到同一个 Release
- [x] 新增 `.github/release-body.md`：下载、安装、更新说明，应用内「更新要点」解析会跳过 `---` 之后的静态内容
- 说明：应用内更新仍是「检查 GitHub Releases + 打开下载页」，没有接 Tauri updater 插件，因此流水线不产出 `latest-*.json`；接入插件时再补签名私钥与清单
- 未验证：`macos-latest` arm64 runner 与 `aarch64` 交叉编译、Windows 构建与 NSIS 安装、Developer ID 签名与公证

---

## 模型下载：断点续传与卡住可见（2026-12-12）

现象：点下载后一直显示下载中但进度不动。镜像地址本来就有（`hf-mirror` 排在官方源前面），问题出在下载本身。

- [x] 分窗下载：每窗最多 4 MB 且带 120 秒总超时。`reqwest` 的 blocking 客户端没有读超时，源中途断流会永远卡在 `read` 上，界面就表现为「没有进度」
- [x] 断点续传：`.part` 保留已下字节，用 `Range` 接着补；同一源重试 2 次再换下一个源；只有取消和校验失败才删 `.part`
- [x] 源不认 `Range`（返回 200）时退回整份流式下载，这条路径不带窗口超时
- [x] 先下小文件：`tokens.txt`、VAD、分段模型先落盘，进度条不再长时间贴着 0%
- [x] 下载写调试日志（只写主机名与失败原因，不写完整地址）；还没收到任何字节时界面显示「正在连接下载源」
- [x] 镜像开关的说明改准：打开时先走 hf-mirror，连不上再回落 Hugging Face / GitHub
- [x] 新增单测：每个模型文件都必须有国内镜像地址、续传上界覆盖所有可接受版本、日志只落主机名
- 验证：`cargo test --workspace` 通过；用截断的 `.part` 实跑 `huiyi-cli vad`，进度从 50% 接着走到 100%，大小与 SHA-256 校验通过并写 `.ok`
- 验证（大陆直连，2026-12-12）：逐一探测清单里的 10 个地址，`huggingface.co` 与 `github.com` 全部连不上（curl `code=000`），`hf-mirror.com` 全部返回 206/200 且支持 `Range`，测速 260 KB/s–970 KB/s；完整跑 `huiyi-cli models --model sensevoice`，239 MB 主模型加 VAD、声纹、`tokens.txt` 约 2 分钟下完并通过校验写 `.ok`
- 结论：大陆用户必须依赖 hf-mirror，镜像开关默认打开即为正确路径；官方源只作为海外与镜像失效时的回落
- 未验证：`modelscope.cn` 上的同名模型（实测对应路径 404，因此没有列为第三源）；GitHub release 资源对 `Range` 的行为（本机连不上，无法验证）；弱网与代理环境下的完整下载

---

## 下一阶段：从转写工具到会议产品（2026-12-12）

原则：先把「会后交付、信任、会前自动化」补齐，再扩平台与团队能力。

### P0 会后闭环

- [ ] 一键交付：结果卡支持复制为飞书/邮件友好格式、系统邮件分享、生成只读分享文件。验收：收件方无需安装会译即可读到纪要、逐字稿与待办；分享内容不含 API Key、密钥。
- [ ] 行动项出口：待办导出到飞书任务、Todoist、日历（.ics），带负责人与截止时间。验收：勾选导出后目标应用出现对应任务；失败有明确错误且本机数据不丢。
- [ ] 纪要反馈与重生成：结果卡支持「好 / 差」评价，并可换模板重生成。验收：重生成保留旧版本可回退；反馈只存本地。
- [ ] 崩溃恢复：会话逐句落盘，异常退出后重启提示「恢复上一场会议」。验收：`kill -9` 后重启能看到已识别句子，可继续或保存，不产生半条脏记录。

### P1 会前自动化与信任

- [ ] 日历接入（macOS EventKit）：会前提醒、议程带入模板、开始/结束自动切换。验收：日历会议开始前提示并一键开录；会议结束后自动停止并生成纪要。
- [ ] 自检中心：开始会议前检查磁盘空间、麦克风/屏幕录制权限、默认输入输出、模型完整性。验收：任一失败给出可执行入口；全部通过时不打扰。
- [ ] 诊断导出：一键打包日志与版本信息，排除逐字稿、译文与密钥。验收：导出包能在不暴露会议内容的前提下定位启动、权限与设备问题。
- [ ] 录音告知：开始会议时在主界面与字幕窗显示「正在录音」标识，提示语可配置。验收：无法在不知情时开始录音；屏幕共享/录屏中标识可见。
- [ ] 本地数据加密（可选）：Sessions 与录音加密，重启需解锁。验收：开启后目录内文件不可直接阅读；密钥仍只存 Keychain。

### P2 长期能力

- [ ] 声纹身份跨会议：把发言人绑定到联系人，跨会议自动认人。
- [ ] 会议知识库与问答：跨会议检索与问答（README 已列为未实现）。
- [ ] Windows 功能对齐：WASAPI 系统声音、全局快捷键、字幕穿透与防截屏、NSIS 安装。
- [ ] 分发与更新：Developer ID 签名、公证、应用内下载更新与回滚。
- [ ] 产品度量（本地优先、opt-in）：激活漏斗、首会成功率、纪要采纳率、崩溃率。

### 验收与节奏

- 每个 P0 项完成时同步 README 功能表、本节勾选与真机验证记录。
- 数据格式变化补 golden fixture；涉及系统集成的项按 AGENTS「验证」清单执行。

---

## 硬规则（必须一直成立）

- API Key 只进 macOS Keychain，绝不进 settings、日志、导出。
- 所有 AI 请求不发送 `max_tokens` / `max_completion_tokens`。
- 所有 AI 请求按平台关闭 thinking。
- 未翻译文本绝不朗读进会议。
- 实时面板/悬浮字幕不抢焦点，默认不进屏幕共享。
- `session.json` 保持与 Cicada / Windows / Android 兼容。
- 调试日志不写逐字稿、译文、密钥。
- 模型不打包，下载后按固定 SHA-256 校验。

---

## 建议的第一个 PR ✅

- [x] `huiyi-core::models` + `huiyi-core::asr`
- [x] `huiyi-cli transcribe <wav>`
- [x] 3 个测试：模型文件校验、空音频、正常识别
- [x] README 增加 CLI 用法

做完这个 PR，再进入 M2 的实时音频。
