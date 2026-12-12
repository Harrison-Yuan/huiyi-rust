import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { ModelDownloadRow } from "./ModelDownloadRow";
import type { AppSettings, MediaPermissionStatus } from "./types";

const MIC_LABELS: Record<string, string> = {
  authorized: "已授权",
  denied: "已拒绝",
  restricted: "受限",
  "not-determined": "未询问",
  unknown: "未知",
};

const PANE_MICROPHONE = "com.apple.preference.security?Privacy_Microphone";
const PANE_SCREEN_RECORDING = "com.apple.preference.security?Privacy_ScreenCapture";

interface Props {
  settings: AppSettings;
  /// 来自 app_info；只有 macOS 才有屏幕录制授权这回事。
  platform?: string;
  onFinish: () => void;
}

/// 首次启动的三步：授权 → 下载识别模型 →（可选）AI 与同传。
/// 不配置 AI 也能记录逐字稿与免费翻译，所以只有权限和模型算必需。
export function SetupView({ settings, platform, onFinish }: Props) {
  const [permissions, setPermissions] = useState<MediaPermissionStatus | null>(
    null,
  );
  const [modelReady, setModelReady] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const refresh = async () => {
    try {
      const [next, models] = await Promise.all([
        api.mediaPermissions(),
        api.modelStatus(),
      ]);
      setPermissions(next);
      setModelReady(
        models.some((model) => model.id === settings.asrModel && model.ready),
      );
    } catch (reason) {
      setNote(String(reason));
    }
  };

  useEffect(() => {
    void refresh();
  }, [settings.asrModel]);

  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | null = null;
    listen("model-ready", () => void refresh())
      .then((unlisten) => {
        if (disposed) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      stop?.();
    };
  }, [settings.asrModel]);

  const openPane = (pane: string) => {
    api.openPrivacySettings(pane).catch((reason) => setNote(String(reason)));
  };

  const requestScreen = async () => {
    setNote(null);
    try {
      const granted = await api.requestScreenPermission();
      setNote(
        granted
          ? "屏幕录制已授权"
          : "请在弹出的系统提示里点「打开系统设置」，勾选会译后重试",
      );
      await refresh();
    } catch (reason) {
      setNote(String(reason));
    }
  };

  // 打开一次采集流，系统才会把会译加进麦克风白名单并弹授权框。
  const requestMic = async () => {
    setNote(null);
    try {
      await api.startMic();
      await api.stopMic();
      setNote(
        "已请求麦克风授权；如果没看到弹框，请到「系统设置 → 隐私与安全性 → 麦克风」里勾选会译",
      );
      await refresh();
    } catch (reason) {
      await refresh();
      setNote(`麦克风没授权：${String(reason)}`);
    }
  };

  const micOk = permissions?.microphone === "authorized";
  const screenOk = permissions?.screenRecording ?? false;
  // 只有 macOS 有「屏幕录制」授权与系统声音采集，其它平台不显示这一项，免得像是没授权。
  const isMac = platform === "macOS";
  const micLabel = permissions
    ? (MIC_LABELS[permissions.microphone] ?? permissions.microphone)
    : "检测中…";
  const screenLabel = permissions
    ? screenOk
      ? "已授权"
      : "未授权"
    : "检测中…";

  return (
    <div className="setup">
      <header className="setup-head">
        <img className="setup-mark" src="/meetra.svg" alt="Meetra" />
        <div>
          <h1>欢迎使用会译</h1>
          <p className="muted">
            授权、下载识别模型，就能开始记录。识别在本机完成，音频不会离开这台电脑。
          </p>
        </div>
      </header>

      <div className="setup-steps">
        <section className="card setup-card">
          <h2>
            <span className="setup-index">1</span>授权
          </h2>
          <div className="status-row">
            <span>麦克风（听自己说话）</span>
            <span className={`pill ${micOk ? "green" : "warn"}`}>
              {micLabel}
            </span>
          </div>
          {isMac && (
            <div className="status-row">
              <span>屏幕与系统录音（听电脑里的声音）</span>
              <span className={`pill ${screenOk ? "green" : "warn"}`}>
                {screenLabel}
              </span>
            </div>
          )}
          <div className="button-row">
            {!micOk && (
              <button className="primary" onClick={() => void requestMic()}>
                请求麦克风授权
              </button>
            )}
            {isMac && !screenOk && (
              <button
                className={micOk ? "primary" : "ghost"}
                onClick={() => void requestScreen()}
              >
                请求屏幕录制授权
              </button>
            )}
            <button
              className="ghost"
              onClick={() => openPane(PANE_MICROPHONE)}
            >
              打开麦克风设置
            </button>
            {isMac && (
              <button
                className="ghost"
                onClick={() => openPane(PANE_SCREEN_RECORDING)}
              >
                打开屏幕录制设置
              </button>
            )}
            <button className="ghost" onClick={() => void refresh()}>
              重新检测
            </button>
          </div>
          {permissions && permissions.guidance.length > 0 && (
            <ol className="guide-list">
              {permissions.guidance.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ol>
          )}
          {!micOk && (
            <p className="hint">
              {isMac
                ? "麦克风没授权也能听电脑里的声音，只是听不到自己说话。"
                : "当前平台只能录麦克风，暂时听不到电脑里的声音。"}
            </p>
          )}
        </section>

        <section className="card setup-card">
          <h2>
            <span className="setup-index">2</span>下载识别模型
          </h2>
          <p className="muted">
            首次使用需要下载一次（约 240 MB），之后开会不用联网。
          </p>
          <ModelDownloadRow model={settings.asrModel} />
        </section>

        <section className="card setup-card">
          <h2>
            <span className="setup-index">3</span>可选：AI 与同传
          </h2>
          <p className="muted">
            不配置也能记录逐字稿、用免费翻译看字幕；配置 AI
            服务后可以生成纪要和更准的翻译，同声传译还需要安装 BlackHole。
          </p>
          <p className="hint">进入后可以在「设置」里随时配置。</p>
        </section>
      </div>

      <footer className="setup-foot">
        {note && <p className="hint">{note}</p>}
        {!modelReady && (
          <p className="hint">
            识别模型还没下载，现在进入也可以，下次开始会议前会再提醒。
          </p>
        )}
        <div className="button-row centered">
          <button className="primary" onClick={onFinish}>
            {modelReady ? "开始使用" : "先进入，稍后下载"}
          </button>
        </div>
      </footer>
    </div>
  );
}
