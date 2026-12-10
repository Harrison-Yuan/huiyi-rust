import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import type { SubtitlePayload, SubtitleStyle } from "./types";

/**
 * 悬浮字幕窗：无边框、透明、置顶、点击穿透。
 * 只负责显示，收到 `subtitle` 事件就换文字，会议结束后清空。
 */
export function SubtitleView() {
  const [style, setStyle] = useState<SubtitleStyle>({
    fontSize: 26,
    opacity: 1,
  });
  const [line, setLine] = useState<SubtitlePayload | null>(null);

  useEffect(() => {
    api.subtitleStyle().then(setStyle).catch(() => {});
    let disposed = false;
    const stops: Array<() => void> = [];
    const add = (stop: Promise<() => void>) => {
      stop
        .then((unlisten) => {
          if (disposed) unlisten();
          else stops.push(unlisten);
        })
        .catch(() => {});
    };
    add(listen<SubtitleStyle>("subtitle-style", (event) => setStyle(event.payload)));
    add(listen<SubtitlePayload>("subtitle", (event) => setLine(event.payload)));
    add(
      listen<{ state: string }>("meeting-state", (event) => {
        if (event.payload.state === "idle") setLine(null);
      }),
    );
    return () => {
      disposed = true;
      stops.forEach((stop) => stop());
    };
  }, []);

  const text = line?.text?.trim() ?? "";
  const translation = line?.translation?.trim() ?? "";
  const empty = !text && !translation;

  return (
    <div className="subtitle-root">
      {empty ? (
        <div className="subtitle-hint">会译字幕 · 会议开始时出现在这里</div>
      ) : (
        <div
          className="subtitle-card"
          style={{ opacity: style.opacity, fontSize: `${style.fontSize}px` }}
        >
          {text && (
            <p className={line?.draft ? "subtitle-source draft" : "subtitle-source"}>
              {text}
            </p>
          )}
          {translation && <p className="subtitle-translation">{translation}</p>}
        </div>
      )}
    </div>
  );
}
