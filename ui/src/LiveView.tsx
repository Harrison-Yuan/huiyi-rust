import type { MeetingState, PartialLine, TranscriptLine } from "./types";

function clock(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const minutes = String(Math.floor(total / 60)).padStart(2, "0");
  const rest = String(total % 60).padStart(2, "0");
  return `${minutes}:${rest}`;
}

interface Props {
  state: MeetingState;
  elapsed: number;
  micEnabled: boolean;
  lines: TranscriptLine[];
  partials: PartialLine[];
  /** 已经插进这场会议的截图，`url` 是 data URL。 */
  snapshots: Array<{ id: string; t: number; url: string }>;
  snapshotBusy: boolean;
  busy: boolean;
  error: string | null;
  onStart: () => void;
  onPause: (paused: boolean) => void;
  onStop: () => void;
  onToggleMic: () => void;
  onSnapshot: () => void;
  onDismissError: () => void;
}

export function LiveView({
  state,
  elapsed,
  micEnabled,
  lines,
  partials,
  snapshots,
  snapshotBusy,
  busy,
  error,
  onStart,
  onPause,
  onStop,
  onToggleMic,
  onSnapshot,
  onDismissError,
}: Props) {
  const running = state === "listening";
  const paused = state === "paused";
  const active = running || paused;

  return (
    <section className="live">
      <header className="live-head">
        <div>
          <h1>实时面板</h1>
          <p className="live-sub">
            {active
              ? "正在收听：电脑里的声音和麦克风会分别识别，逐字稿实时写入会议记录。"
              : "点「开始会议」后，电脑里播放的声音和麦克风会一起听。"}
          </p>
        </div>
        <div className="live-status">
          <span
            className={`live-dot ${running ? "on" : paused ? "paused" : ""}`}
          />
          <span>{running ? "收听中" : paused ? "已暂停" : "未开始"}</span>
          <b className="live-clock">{clock(elapsed)}</b>
        </div>
      </header>

      {error && (
        <div className="banner error live-banner">
          <span>{error}</span>
          <button onClick={onDismissError}>关闭</button>
        </div>
      )}

      <div className="live-controls">
        {!active ? (
          <button className="primary" disabled={busy} onClick={onStart}>
            {busy ? "正在加载识别模型…" : "开始会议"}
          </button>
        ) : (
          <>
            <button
              className="primary"
              disabled={busy}
              onClick={() => onPause(running)}
            >
              {running ? "暂停" : "继续"}
            </button>
            <button className="ghost" disabled={busy} onClick={onStop}>
              停止并保存
            </button>
            <button
              className={`ghost ${micEnabled ? "" : "off"}`}
              onClick={onToggleMic}
            >
              {micEnabled ? "麦克风开" : "麦克风关"}
            </button>
            <button
              className="ghost"
              disabled={snapshotBusy}
              onClick={onSnapshot}
            >
              {snapshotBusy ? "选区截图…" : "截图插入"}
            </button>
          </>
        )}
      </div>

      {snapshots.length > 0 && (
        <div className="live-snips">
          {snapshots.map((snapshot) => (
            <figure key={snapshot.id} className="live-snip">
              <img src={snapshot.url} alt={`截图 ${clock(snapshot.t)}`} />
              <figcaption>{clock(snapshot.t)}</figcaption>
            </figure>
          ))}
        </div>
      )}

      <div className="live-body">
        {lines.length === 0 && partials.length === 0 ? (
          <div className="live-empty">
            {active ? "在等声音…" : "还没有逐字稿"}
          </div>
        ) : (
          <ol className="live-lines">
            {lines.map((line) => (
              <li key={line.id} className="live-line">
                <span className="live-time">{clock(line.t)}</span>
                <span
                  className={`live-tag ${line.speaker === "me" ? "me" : "them"}`}
                >
                  {line.speaker === "me" ? "麦克风" : "电脑"}
                </span>
                <p>{line.src}</p>
                {line.dst && <p className="live-dst">{line.dst}</p>}
              </li>
            ))}
            {partials.map((partial) => (
              <li
                key={`partial-${partial.source}`}
                className="live-line partial"
              >
                <span className="live-time">{clock(partial.start)}</span>
                <span
                  className={`live-tag ${partial.source === "mic" ? "me" : "them"}`}
                >
                  {partial.source === "mic" ? "麦克风" : "电脑"}
                </span>
                <div>
                  <p>
                    {partial.text}
                    <span className="live-caret" />
                  </p>
                  {partial.dst && <p className="live-dst">{partial.dst}</p>}
                </div>
              </li>
            ))}
          </ol>
        )}
      </div>
    </section>
  );
}
