# 会译 · huiyi-rust

会译的 Rust + Tauri 重写版，先以 macOS 为第一个目标平台。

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
cd ui && npm install
cd .. && ./scripts/cargo-macos.sh check --workspace
./scripts/cargo-macos.sh test --workspace
npm --prefix ui run dev
```

运行桌面应用：

```bash
./scripts/cargo-macos.sh run -p huiyi-rust
```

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

# 单独翻译一句话；--engine 可选 auto/ai/volcengine/yandex/transmart/google/bing
./scripts/cargo-macos.sh run -p huiyi-cli -- translate "Hello, this is a test." --source en --target zh-CN
```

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
crates/huiyi-core       领域模型、设置、会议记录、AI 客户端、音频帧与重采样、模型下载、识别、VAD、实时听写、翻译、纪要
crates/huiyi-platform   平台服务（macOS Keychain、麦克风、系统声音）
crates/huiyi-cli        命令行（模型管理、离线识别、VAD 断句、会议模拟、翻译）
src-tauri               Tauri 应用、命令、托盘
ui                      React 界面
```
