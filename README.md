# 会译 Meetra

会译（英文名 Meetra）的 Rust + Tauri 重写版，先以 macOS 为第一个目标平台。

未完成任务与里程碑见 [docs/roadmap.md](docs/roadmap.md)；协作约定（硬规则、命令、验证方式）见 [AGENTS.md](AGENTS.md)。

## 功能

| 模块 | 能做什么 |
| --- | --- |
| 实时记录 | 麦克风与系统声音两路 16 kHz 采集、多相 FIR 重采样、Silero VAD 断句、SenseVoice / Whisper 识别、实时草稿与逐句时间戳；「设置 → 常规 → 本机模型」统一显示识别、断句、声纹与会后分段模型的状态，支持一键补齐；开启保留录音与声纹后自动预取分段模型 |
| 会议场景 | 线上会议分「电脑 / 麦克风」两路；线下多人会议共用一支麦克风，按声纹把在场每个人标成发言人 1、2…，实时面板与记录页随声音切换标签，开会前在面板上直接切换 |
| 翻译 | 整句译文写进 `session.json` 的 `dst`，正在说的话按秒刷新草稿译文；默认开启免费机翻（只把文字发给翻译服务，可随时关），AI 优先、机翻兜底。实时面板常驻翻译条：会中随时开关、改「译成我的语言」与「同传译成对方语言」 |
| 会后纪要 | 会中约 45 秒滚动更新，结束后按模板生成；15 个内置模板（周会、需求评审、复盘、面试、课程…），写出标题、摘要、议题、结论、待办与术语，可复制成自己的模板；超长会议分块合并 |
| 同声传译 | 按住右 Option（或窗口内按键）说中文，识别 → 翻译 → 合成，经 BlackHole 送进会议软件；只朗读翻译成功的译文 |
| 记录管理 | 搜索（逐字稿与纪要）、分组、归档、逐句标星、发言人改名与显示模式、声纹分人、词库纠正、待办中心、导出 Markdown / TXT / SRT / VTT |
| 录音与回放 | 两路 WAV 会后混成单声道并压成 `audio.m4a`（可设保留天数）；保留录音的会议结束后按整场重算发言人、两人连着说的话自动切开；逐字稿点句回放、暂停/继续与进度条；导入音视频离线识别，可中途取消 |
| 悬浮字幕 | 会议开始即自动显示（可在设置里关闭）；无边框透明置顶、跨 Space、全屏应用上方可见、点击穿透不抢焦点、默认不进屏幕共享（可切换） |
| macOS 集成 | 菜单栏控制、全局右 Option（未授权时 Carbon 组合键兜底）、登录启动、单实例、截图插图、系统通知、会议应用与「谁在用麦克风」检测、麦克风热插拔自动重连、悬浮窗防截屏 |
| 权限引导 | 首次启动两步：麦克风 / 屏幕录制授权 →（可选）识别模型下载；不下载也能先进入，在实时面板里后台继续下载。辅助功能 / 输入监控、麦克风、屏幕录制、BlackHole 安装的引导都可在设置页直接跳转系统面板 |
| 设置 | 按「常规 / 纪要 / 设备与权限 / 关于」分类，日常项不再和低频配置混在一页；改动即自动保存（400ms 防抖），不再有保存按钮；数据目录可更换并自动复制现有数据；翻译的开关与语言在实时面板，设置里只留翻译源；云同步与跨设备配对收进「数据与存储」的高级折叠区 |
| 更新与发布 | 应用内检查 GitHub Releases 最新版本；推 `v*` tag 自动构建 macOS DMG 与 Windows NSIS 安装包，按提交前缀生成更新说明，产出分平台 SHA-256 校验和 |

数据与旧版互通：会议记录是 `session.json`（camelCase、ISO-8601 UTC 整秒），字段与 Cicada 兼容，可选字段缺省也能读；设置里未识别的字段会原样保留。密钥只存 macOS Keychain。

已知限制：远程识别（Remote ASR）、视频链接下载、会议问答尚未实现；屏幕共享防截屏、Carbon 兜底、开机启动、Developer ID 签名与公证等需要人工在真机确认（见 [docs/roadmap.md](docs/roadmap.md) 的验证记录）。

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

## 平台支持

macOS 是主要目标平台，Windows 目前只做到「能编译、能启动」：

- 能用的：会议记录、逐字稿识别与模型下载、词库、待办、纪要（配好 AI Key 后）、导出、导入（需要自备 `ffmpeg`）、托盘与单实例
- 还没有实现的：密钥存储、系统声音采集、全局按住说话、悬浮字幕的点击穿透与防截屏、开机启动、系统通知、截图、会议应用与麦克风占用检测、系统语音合成、自动切换默认输入（虚拟麦克风）

Windows 上这些能力会明确报「当前平台还不支持」，不再显示成已授权或已生效；打包目标是 NSIS，见 `src-tauri/tauri.windows.conf.json`。Windows 开发同上：装好 Rust（MSVC 工具链）后 `pnpm install && npm --prefix ui install && pnpm dev`。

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
也可以在「设置 → 数据与存储」里更换数据目录：选空文件夹会把现有数据复制过去（旧目录保留），重启后生效；位置记在 `~/Library/Application Support/Meetra/location.json`（Windows 在 `%APPDATA%\Meetra`），密钥仍在系统钥匙串、不随目录迁移。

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
