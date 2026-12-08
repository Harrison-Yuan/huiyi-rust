# 会译 · huiyi-rust

会译的 Rust + Tauri 重写版，先以 macOS 为第一个目标平台。

当前是第一个可运行切片：

- Tauri 2 托盘应用与主窗口
- 会议记录读取（与现有 `session.json` 字段兼容）
- 设置读写，未识别的字段会原样保留
- macOS Keychain 保存 AI 服务密钥
- OpenAI 兼容服务的连通性检查与模型列表
- 麦克风电平测试

## 技术栈

- Rust 2021
- Tauri 2
- React + TypeScript + Vite
- `huiyi-core`：不依赖界面的领域层
- `huiyi-platform`：macOS Keychain、麦克风采集

## 开发

```bash
cd ui && npm install
cd .. && cargo check
cargo test
npm --prefix ui run dev
```

运行桌面应用：

```bash
cargo run -p huiyi-rust
```

首次运行会创建 `~/Library/Application Support/HuiYi`；设置可用 `HUIYI_DATA` 指向其他目录。

## 目录

```text
crates/huiyi-core       领域模型、设置、会议记录、AI 客户端
crates/huiyi-platform   平台服务（当前为 macOS Keychain 与麦克风）
src-tauri               Tauri 应用、命令、托盘
ui                      React 界面
```
