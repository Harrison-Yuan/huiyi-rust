import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import type { ModelFileStatus, ModelProgressPayload } from "./types";

function formatBytes(bytes: number): string {
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(2)} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  if (bytes >= 1_000) return `${Math.round(bytes / 1_000)} KB`;
  return `${bytes} B`;
}

interface Props {
  model: string;
  /** 后台已经在下载时，从全局 model-progress 传进来，任何页面都能看到进度。 */
  progress?: { downloaded: number; total: number } | null;
  downloading?: boolean;
  /** 下载结束（完成、失败或取消）时通知外层清掉全局状态。 */
  onSettled?: () => void;
}

/// 识别模型的下载状态与入口：没有它就没法开始会议，设置页与首次引导共用。
export function ModelDownloadRow({
  model,
  progress: externalProgress,
  downloading,
  onSettled,
}: Props) {
  const [status, setStatus] = useState<ModelFileStatus | null>(null);
  const [localProgress, setLocalProgress] = useState<{
    downloaded: number;
    total: number;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const refresh = () => {
    api
      .modelStatus()
      .then((list) => setStatus(list.find((item) => item.id === model) ?? null))
      .catch(() => {});
  };

  useEffect(() => {
    void refresh();
  }, [model]);

  // 下载识别模型会顺带补齐断句与声纹；别的卡片下载完，这里的行也要跟着变绿。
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
  }, [model]);

  useEffect(() => {
    let disposed = false;
    const stops: Array<() => void> = [];
    listen<ModelProgressPayload>("model-progress", (event) => {
      if (event.payload.model !== model) return;
      setLocalProgress({
        downloaded: event.payload.downloaded,
        total: event.payload.total,
      });
    })
      .then((stop) => (disposed ? stop() : stops.push(stop)))
      .catch(() => {});
    return () => {
      disposed = true;
      stops.forEach((stop) => stop());
    };
  }, [model]);

  const download = async () => {
    setBusy(true);
    setNote(null);
    setLocalProgress({
      downloaded: status?.verifiedBytes ?? 0,
      total: status?.totalBytes ?? 0,
    });
    try {
      await api.downloadModel(model);
      refresh();
      setNote("模型已下载并通过校验");
    } catch (reason) {
      const message = reason instanceof Error ? reason.message : String(reason);
      setNote(message.includes("下载已取消") ? "已取消下载" : message);
      refresh();
    } finally {
      setBusy(false);
      setLocalProgress(null);
      onSettled?.();
    }
  };

  const cancel = () => {
    setNote("正在取消…");
    api
      .cancelModelDownload()
      .catch(() => {})
      .finally(() => onSettled?.());
  };

  // 自己点的下载和别处（首次引导 / 实时面板）发起的下载可能同时存在，按同一份状态显示。
  const active = busy || !!downloading;
  const progress = localProgress ?? externalProgress ?? null;
  const percent =
    progress && progress.total > 0
      ? Math.min(100, (progress.downloaded / progress.total) * 100)
      : 0;

  return (
    <div className="model-row">
      <div className="model-row-head">
        {status?.ready ? (
          <span className="pill green">
            已就绪 · {formatBytes(status.totalBytes)}
          </span>
        ) : (
          <span className="muted">
            未下载
            {status ? ` · 共 ${formatBytes(status.totalBytes)}` : ""}
            {status && status.verifiedBytes > 0
              ? `（已下载 ${formatBytes(status.verifiedBytes)}）`
              : ""}
          </span>
        )}
        {active ? (
          <button className="ghost small" onClick={cancel}>
            取消下载
          </button>
        ) : status?.ready ? null : (
          <button className="ghost small" onClick={() => void download()}>
            下载模型
          </button>
        )}
      </div>
      {active && progress && (
        <div className="model-bar">
          <span className="track">
            <span className="fill" style={{ width: `${percent}%` }} />
          </span>
          <span className="muted">
            {percent.toFixed(0)}% · {formatBytes(progress.downloaded)} /{" "}
            {formatBytes(progress.total)}
          </span>
        </div>
      )}
      {note && <p className="hint">{note}</p>}
    </div>
  );
}
