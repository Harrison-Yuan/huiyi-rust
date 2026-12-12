---

## 下载

- macOS：`Meetra_<版本>_aarch64.dmg`（Apple Silicon，macOS 13 及以上）
- Windows：`Meetra_<版本>_x64-setup.exe`（Windows 10/11）
- 校验和：`SHA256SUMS-macos.txt` / `SHA256SUMS-windows.txt`

## 安装

- macOS：打开 DMG，把「Meetra」拖进「应用程序」。未签名版本首次打开时，到「系统设置 → 隐私与安全性」点「仍要打开」。
- Windows：运行安装包，SmartScreen 提示时点「更多信息 → 仍要运行」。
- 首次使用需要在「设置 → AI 服务」里填自己的 API Key；识别模型会在「设置 → 常规 → 本机模型」里按需下载。
- 模型下载默认优先走国内镜像，中断后可以从断点接着下；进度长时间不动时会自动换源并在界面上报错。

## 更新

- 应用只检查 GitHub Releases 上的最新正式版，在设置页提示新版本并打开下载页，不会在后台替换安装包。
- 想留在旧版本可以跳过升级，历史安装包仍可在 Releases 中找到。
