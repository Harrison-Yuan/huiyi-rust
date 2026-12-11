# 会译 Meetra · huiyi-rust

会译（英文名 Meetra）的 Rust + Tauri 重写版，先以 macOS 为第一个目标平台。

未完成任务与里程碑见 [docs/roadmap.md](docs/roadmap.md)。

当前是第一个可运行切片：

- Tauri 2 托盘应用与主窗口
- 会议记录读取（与现有 `session.json` 字段兼容）
- 设置读写，未识别的字段会原样保留
- macOS Keychain 保存 AI 服务密钥
- OpenAI 兼容服务的连通性检查与模型列表
- 离线识别命令行：模型下载与 SHA-256 校验、SenseVoice / Whisper 识别
- 麦克风与系统声音统一输出 16 kHz 单声道帧（多相 FIR 重采样），Silero VAD 自动断句
- 实时面板：开始/暂停/停止会议，两路逐字稿与实时草稿，结束后写入 `session.json`
- 字幕翻译：AI 优先、免费机器翻译兜底，草稿与整句都能出译文
- 会后纪要：结束后按模板生成标题、摘要、议题、结论、待办与术语
- 15 个内置纪要模板（周会、需求评审、复盘、面试、课程…），可复制成自己的模板
- 记录搜索（逐字稿与纪要）、分组、归档/恢复、逐句标星
- 发言人改名与显示模式（姓名 / 姓名（编号）/ 仅编号）
- 声纹分人：CAM++ 声纹按声音在线聚类，把同一路里的不同声音标成发言人 1、2…
- 词库：术语、别名、误听写法，识别后自动替换成标准写法
- 待办中心：汇总所有会议的待办，勾选完成，导出 `.ics` 日历
- 语音合成：文本经 `say` 合成 16 kHz PCM，按语言选声音（同传基础）
- 同传链路：识别 → 翻译 → 合成译文语音，只朗读成功译文（`huiyi-cli interpret`）
- 按住说话同传：全局按住右 Option（需辅助功能授权）或窗口内右 Option，采集 → 识别 → 翻译 → 朗读，播放中自动跳过防自回声
- 虚拟麦克风：检测 BlackHole / Loopback / Soundflower，显示驱动路径与 SHA-256，可一键切换/恢复默认输入（需 SwitchAudioSource）
- 本地录音：两路 WAV 会后混成单声道、压成 `audio.m4a`，可设保留天数
- 逐字稿点句回放：从任意一句的原声位置开始播
- 导入音频/视频：拖进窗口或点「导入音视频」，解码后离线识别成会议记录
- 导出 Markdown / TXT / 双语 SRT / WebVTT 字幕
- 麦克风电平测试
- ScreenCaptureKit 系统声音采集与电平测试（首次使用需要「屏幕与系统录音」权限）

## 技术栈

- Rust 2021
- Tauri 2
- React + TypeScript + Vite
- `huiyi-core`：不依赖界面的领域层
- `huiyi-platform`：macOS Keychain、麦克风、ScreenCaptureKit

## 开发

```bash
pnpm install          # 根目录：Tauri CLI
npm --prefix ui install
pnpm dev              # 启动 Vite + 编译 Rust + 打开窗口
```

前端单独调试、后端单独运行（两条终端）：

```bash
npm --prefix ui run dev
./scripts/cargo-macos.sh run -p huiyi-rust
```

检查与测试：

```bash
./scripts/cargo-macos.sh check --workspace
./scripts/cargo-macos.sh test --workspace
```

`./scripts/cargo-macos.sh` 会补 Swift 兼容库搜索路径；`.cargo/config.toml` 里已经补了 `/usr/lib/swift` 的 rpath，一般 `cargo` 直接跑也可以。

不打开界面的离线识别（CLI）：

```bash
# 下载并校验模型（SenseVoice、Silero VAD、CAM++）
./scripts/cargo-macos.sh run -p huiyi-cli -- models

# 对 16 kHz 单声道 WAV 做识别；模型缺失时会自动先下载
./scripts/cargo-macos.sh run -p huiyi-cli -- transcribe <wav>

# 可选语言、线程数与 JSON 输出
./scripts/cargo-macos.sh run -p huiyi-cli -- transcribe <wav> --language zh --threads 4 --json

# 只用 VAD 断句（约 1.8 MB 模型），按 100 ms 分块模拟实时收集
./scripts/cargo-macos.sh run -p huiyi-cli -- vad <wav>

# 模拟一场会议：VAD 断句 → 识别，打印逐字稿与实时草稿
./scripts/cargo-macos.sh run -p huiyi-cli -- listen <wav>

# 跑完整会议流程并写入 session.json（适合验证记录格式）
./scripts/cargo-macos.sh run -p huiyi-cli -- meeting <wav>

# 会议同时出译文（草稿与整句都会翻），译文写入 session.json 的 dst 字段
./scripts/cargo-macos.sh run -p huiyi-cli -- meeting <wav> --translate --target zh-CN

# 会议同时保留本地录音，会后归档为会话文件夹里的 audio.m4a
./scripts/cargo-macos.sh run -p huiyi-cli -- meeting <wav> --keep-audio

# 导入音频/视频，解码 → VAD 断句 → 识别，生成一条会议记录
./scripts/cargo-macos.sh run -p huiyi-cli -- import <file> --title 产品评审

# 导出会议记录（md/txt/srt/srt-source/vtt），默认写到「下载」文件夹
./scripts/cargo-macos.sh run -p huiyi-cli -- export <会议 id> --format srt --out /tmp/会议.srt

# 单独翻译一句话；--engine 可选 auto/ai/volcengine/yandex/transmart/google/bing
./scripts/cargo-macos.sh run -p huiyi-cli -- translate "Hello, this is a test." --source en --target zh-CN
```

导入依赖解码器：装了 `ffmpeg` 可以读视频容器；没有时用 macOS 自带的 `afconvert`（只读音频轨）。
会后归档同理：优先 `afconvert` 压 AAC，失败时保留 `audio.wav`。

模型文件落在 `~/Library/Application Support/HuiYi/models`（可用 `HUIYI_DATA` 改），
每个文件下载后按固定 SHA-256 校验，通过后写 `.ok` 标记；默认优先国内镜像，
加 `--official` 优先官方源。

`scripts/cargo-macos.sh` 只是补上 ScreenCaptureKit Swift 桥接库需要的兼容库搜索路径；装有完整 Xcode 的机器也可以直接 `cargo`。

首次运行会创建 `~/Library/Application Support/HuiYi`；设置可用 `HUIYI_DATA` 指向其他目录。

不打开窗口，快速检查系统声音权限与电平：

```bash
./scripts/cargo-macos.sh run -p huiyi-rust -- --probe-system-audio
```

macOS 会弹窗要求允许「屏幕与系统录音」。开发时通常授权给终端或 IDE，授权后重启终端再试。

## 目录

```text
crates/huiyi-core       领域模型、设置、会议记录、AI 客户端、音频帧与重采样、模型下载、识别、VAD、实时听写、翻译、纪要、模板、发言人、声纹分人、词库、待办、同传、语音合成、录音、导入、导出
crates/huiyi-platform   平台服务（macOS Keychain、麦克风、系统声音、音频播放、设备检测）
crates/huiyi-cli        命令行（模型管理、离线识别、VAD 断句、会议模拟、翻译、语音合成、导入、导出）
src-tauri               Tauri 应用、命令、托盘
ui                      React 界面
```
