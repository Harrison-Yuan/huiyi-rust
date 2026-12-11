import { useState } from "react";
import type {
  MeetingNotes,
  MeetingState,
  PartialLine,
  TranscriptLine,
} from "./types";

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
  /** 会中滚动生成的纪要；还没生成时为 null。 */
  notes: MeetingNotes | null;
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
  notes,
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
  const [tab, setTab] = useState<"transcript" | "notes">("transcript");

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

      <div className="live-tabs">
        <button
          className={tab === "transcript" ? "active" : ""}
          onClick={() => setTab("transcript")}
        >
          逐字稿
        </button>
        <button
          className={tab === "notes" ? "active" : ""}
          onClick={() => setTab("notes")}
        >
          纪要
        </button>
      </div>

      {tab === "notes" ? (
        <div className="live-body">
          {notes ? (
            <article className="live-notes">
              {notes.title && <h2>{notes.title}</h2>}
              {notes.summary && (
                <p className="live-notes-summary">{notes.summary}</p>
              )}
              {notes.topics.length > 0 && (
                <section>
                  <h3>议题</h3>
                  {notes.topics.map((topic) => (
                    <div className="live-note-topic" key={topic.start + topic.title}>
                      <b>
                        {clock(topic.start)} · {topic.title}
                      </b>
                      {topic.summary && <p>{topic.summary}</p>}
                      {topic.points.length > 0 && (
                        <ul>
                          {topic.points.map((point, index) => (
                            <li key={index}>{point}</li>
                          ))}
                        </ul>
                      )}
                    </div>
                  ))}
                </section>
              )}
              {notes.sections?.map((section) => (
                <section key={section.key}>
                  <h3>{section.title}</h3>
                  <ul>
                    {section.items.map((item, index) => (
                      <li key={index}>
                        {item.text}
                        {item.owner && <span className="muted"> · {item.owner}</span>}
                        {item.due && <span className="muted"> · {item.due}</span>}
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
              {notes.conclusions.length > 0 && (
                <section>
                  <h3>结论</h3>
                  <ul>
                    {notes.conclusions.map((item, index) => (
                      <li key={index}>{item.text}</li>
                    ))}
                  </ul>
                </section>
              )}
              {notes.todos.length > 0 && (
                <section>
                  <h3>待办</h3>
                  <ul>
                    {notes.todos.map((item, index) => (
                      <li key={index}>
                        {item.text}
                        {item.owner && <span className="muted"> · {item.owner}</span>}
                        {item.due && <span className="muted"> · {item.due}</span>}
                      </li>
                    ))}
                  </ul>
                </section>
              )}
              {notes.terms.length > 0 && (
                <section>
                  <h3>术语</h3>
                  <div className="term-row">
                    {notes.terms.map((term) => (
                      <span className="term" key={term.name}>
                        <b>{term.name}</b>
                        {term.note && <span>{term.note}</span>}
                      </span>
                    ))}
                  </div>
                </section>
              )}
            </article>
          ) : (
            <div className="live-empty">
              {active
                ? "会议进行中约 45 秒更新一次纪要…"
                : "这场会议还没有纪要"}
            </div>
          )}
        </div>
      ) : (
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
      )}
    </section>
  );
}
