# AGENTS.md

会译（英文名 Meetra）是 macOS 会议助手的 Rust + Tauri 重写版：把电脑里播放的声音与麦克风里说的话实时变成双语逐字稿、悬浮字幕与会后纪要，并支持按住说话的同声传译。行为、数据格式与算法参考 C#/WPF 版会译（`../huiyi`），界面不照搬。

未完成的里程碑见 [docs/roadmap.md](docs/roadmap.md)。

## 硬规则

- 密钥只进 macOS Keychain（`huiyi-platform::keychain`），绝不进 `settings.json`、日志或导出文件。
- 所有 AI 请求都走 `huiyi-core::ai`：**不得带 `max_tokens` / `max_completion_tokens`**；按 `ProviderPreset::thinking_off` 关闭深度思考（`thinking.type = disabled` 或 `enable_thinking = false`）；内容放在 system message。平台差异只出现在 `providers.rs` 的预设里，不要在其他地方写特例。
- 只朗读翻译成功的译文，绝不把原文念进会议（`interpret.rs` 的 `spoke` 判断）。
- 不打包识别模型与虚拟声卡；模型按固定大小与 SHA-256 下载校验（`models.rs`），通过后写 `.ok` 标记。
- 悬浮字幕窗不抢焦点、点击穿透、默认不出现在屏幕共享里（`floating.rs` 改 `NSWindow` 的 `level` / `collectionBehavior` / `sharingType`）。
- `huiyi-core` 不依赖界面；采集回调线程只做 VAD 与投递，识别在 `huiyi-listen` 工作线程，翻译在 `TranslationWorker` 线程，界面只收事件。
- 音频帧不经过 WebView IPC：跨 IPC 的只有电平（`mic-event` / `system-audio-event` 的 `level`）与文本。
- `session.json` 与 Cicada 兼容：camelCase、ISO-8601 UTC 整秒（`2026-12-08T06:30:00Z`），可选字段用 `skip_serializing_if`。
- 调试日志不写逐字稿、译文与密钥。
- 中文名「会译」，英文名「Meetra」；界面用词：发言人、实时面板、悬浮字幕、逐字稿、同声传译。

## 结构

```text
crates/huiyi-core       领域层：模型、识别、VAD、听写、会议、翻译、纪要、声纹、词库、待办、同传、录音、导入导出、同步、配对、更新
crates/huiyi-platform   平台层：Keychain、麦克风、系统声音、播放、设备/虚拟麦克风、快捷键、悬浮窗、登录项、会议应用与麦克风占用、通知、截图、权限
crates/huiyi-cli        命令行：模型管理、离线识别、VAD、会议模拟、翻译、语音合成、导入导出
src-tauri               桌面壳：Tauri 命令、事件、托盘、打包配置
ui                      React 界面（主窗口与 `?window=subtitle` 悬浮字幕窗）
```

## 命令

```bash
pnpm install && npm --prefix ui install
pnpm dev                                            # Vite + Rust + 窗口
./scripts/cargo-macos.sh check --workspace
./scripts/cargo-macos.sh test --workspace
./scripts/cargo-macos.sh run -p huiyi-rust -- --probe-system-audio
./scripts/cargo-macos.sh run -p huiyi-cli -- meeting <wav> --translate --target zh-CN
cargo tauri build --debug --bundles app             # 出 .app，实机点一遍
```

只装 Command Line Tools 的机器用 `./scripts/cargo-macos.sh`（补 Swift 兼容库搜索路径）；`.cargo/config.toml` 已补 `/usr/lib/swift` 的 rpath。

## 验证

- 改动前后跑 `./scripts/cargo-macos.sh test --workspace`；领域层新增逻辑要带单测，数据格式改动要更新 golden fixture（`crates/huiyi-core/tests/`）。
- 界面与系统集成改动要真实启动一次：`cargo tauri build --debug --bundles app` → `open`，确认单实例、托盘菜单、关闭只收起、`quit` 后进程归零。
- 以下需要人工在真机上确认，代码里已注明未验证：屏幕共享里看不到字幕窗、Carbon 兜底在未授权时可用、SMAppService 开机启动、交互式截图与系统通知、「谁在用麦克风」的正向 case、Developer ID 签名与公证。
- 需要模型文件的长跑（1 小时会议内存/CPU）在有模型的机器上做。

## 约定

- Conventional Commits（`feat:` / `fix:` / `docs:` / `test:` / `chore:`），主题全部用中文，一句话说清用户得到什么。
- 一次提交一件事；注释写「为什么」，不写「做了什么」。
- 用户可见的变化同步更新 `README.md` 与 `docs/roadmap.md` 的勾选和验证记录。
- 参考实现映射见 `docs/roadmap.md`；改动行为前先读对应的 C# 源文件，确认语义一致。
