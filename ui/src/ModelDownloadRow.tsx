import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import type { ModelFileStatus } from "./types";

function formatBytes(bytes: number): string {
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(2)} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  if (bytes >= 1_000) return `${Math.round(bytes / 1_000)} KB`;
  return `${bytes} B`;
}

interface Props {
  model: string;
  /** 下载由 App 层统一发起，切页面不会打断，回到页面还能接着看进度。 */
  downloading?: boolean;
  progress?: { downloaded: number; total: number } | null;
  note?: string | null;
  onDownload?: (model: string) => void;
  onCancel?: (model: string) => void;
}

/// 单个模型的下载状态与入口：设置页、首次引导与实时面板共用。
export function ModelDownloadRow({
  model,
  downloading,
  progress,
  note,
  onDownload,
  onCancel,
}: Props) {
  const [status, setStatus] = useState<ModelFileStatus | null>(null);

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

  const active = !!downloading;
  // 一个字节都没到，说明还卡在连源，别让用户以为卡在 0%。
  const connecting = active && (!progress || progress.downloaded === 0);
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
            {connecting
              ? "正在连接下载源"
              : active
                ? "下载中"
                : "未下载"}
            {status ? ` · 共 ${formatBytes(status.totalBytes)}` : ""}
            {status && status.verifiedBytes > 0 && !active
              ? `（已下载 ${formatBytes(status.verifiedBytes)}）`
              : ""}
          </span>
        )}
        {active ? (
          <button
            className="ghost small"
            onClick={() => onCancel?.(model)}
            disabled={!onCancel}
          >
            取消下载
          </button>
        ) : status?.ready ? null : (
          <button
            className="ghost small"
            onClick={() => onDownload?.(model)}
            disabled={!onDownload}
          >
            下载模型
          </button>
        )}
      </div>
      {active && progress && progress.total > 0 && (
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
