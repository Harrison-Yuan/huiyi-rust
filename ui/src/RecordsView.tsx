import type { Session, SessionSummary, TranscriptLine } from "./types";
import {
  formatClock,
  formatDate,
  formatDuration,
  speakerLabel,
} from "./format";

interface Props {
  sessions: SessionSummary[];
  selectedId: string | null;
  session: Session | null;
  loading: boolean;
  importing: boolean;
  exportPath: string | null;
  playingLineId: string | null;
  onSelect: (id: string) => void;
  onRefresh: () => void;
  onCreateDemo: () => void;
  onImport: () => void;
  onExport: (format: string) => void;
  onReveal: (path: string) => void;
  onPlayLine: (line: TranscriptLine) => void;
}

export function RecordsView({
  sessions,
  selectedId,
  session,
  loading,
  importing,
  exportPath,
  playingLineId,
  onSelect,
  onRefresh,
  onCreateDemo,
  onImport,
  onExport,
  onReveal,
  onPlayLine,
}: Props) {
  return (
    <div className="records">
      <header className="page-head">
        <div>
          <h1>会议记录</h1>
          <p className="muted">
            {sessions.length > 0
              ? `本机共 ${sessions.length} 场会议 · 也可以把音频/视频拖进窗口导入`
              : "本机还没有会议 · 把音频/视频拖进窗口就能导入"}
          </p>
        </div>
        <div className="head-actions">
          <button className="ghost" onClick={onRefresh} disabled={loading}>
            刷新
          </button>
          <button className="ghost" onClick={onImport} disabled={importing}>
            {importing ? "正在导入…" : "导入音视频"}
          </button>
          <button className="primary" onClick={onCreateDemo} disabled={loading}>
            导入示例会议
          </button>
        </div>
      </header>

      {sessions.length === 0 ? (
        <section className="empty-card">
          <div className="empty-mark">译</div>
          <h2>记录会出现在这里</h2>
          <p className="muted">
            会译把每场会议存成一个文件夹，里面有逐字稿、纪要和本地录音。把音频或视频拖进窗口就能导入，也可以先用示例会议看看界面。
          </p>
          <div className="button-row centered">
            <button className="primary" onClick={onImport} disabled={importing}>
              {importing ? "正在导入…" : "导入音视频"}
            </button>
            <button className="ghost" onClick={onCreateDemo}>
              创建一场示例会议
            </button>
          </div>
        </section>
      ) : (
        <div className="records-body">
          <aside className="session-list">
            {sessions.map((item) => (
              <button
                key={item.id}
                className={`session-card ${item.id === selectedId ? "selected" : ""}`}
                onClick={() => onSelect(item.id)}
              >
                <span className="session-title">{item.displayTitle}</span>
                <span className="session-meta">
                  {formatDate(item.startedAt)} ·{" "}
                  {formatDuration(item.durationSeconds)}
                </span>
                <span className="session-badges">
                  <span className="pill">{item.lineCount} 句</span>
                  {item.hasNotes && <span className="pill indigo">有纪要</span>}
                  {item.hasAudio && <span className="pill green">有录音</span>}
                </span>
              </button>
            ))}
          </aside>

          <section className="session-detail">
            {!session ? (
              <div className="detail-placeholder">
                <p className="muted">
                  {loading ? "正在读取…" : "选择左边的一场会议"}
                </p>
              </div>
            ) : (
              <SessionDetail
                session={session}
                exportPath={exportPath}
                playingLineId={playingLineId}
                onExport={onExport}
                onReveal={onReveal}
                onPlayLine={onPlayLine}
              />
            )}
          </section>
        </div>
      )}
    </div>
  );
}

function SessionDetail({
  session,
  exportPath,
  playingLineId,
  onExport,
  onReveal,
  onPlayLine,
}: {
  session: Session;
  exportPath: string | null;
  playingLineId: string | null;
  onExport: (format: string) => void;
  onReveal: (path: string) => void;
  onPlayLine: (line: TranscriptLine) => void;
}) {
  const notes = session.notes;
  const conclusions = notes?.conclusions ?? [];
  const todos = notes?.todos ?? [];
  const terms = notes?.terms ?? [];

  return (
    <div className="detail-scroll">
      <header className="detail-head">
        <div>
          <h2>{session.title}</h2>
          <p className="muted">
            {formatDate(session.startedAt)}
            {session.endedAt ? ` – ${formatDate(session.endedAt)}` : ""}
          </p>
        </div>
        <div className="detail-stats">
          <span className="pill">{session.lines.length} 句</span>
          {session.hasAudio && <span className="pill green">本地录音</span>}
        </div>
      </header>

      <div className="export-row">
        <button className="ghost small" onClick={() => onExport("md")}>
          导出 Markdown
        </button>
        <button className="ghost small" onClick={() => onExport("txt")}>
          纯文本
        </button>
        <button className="ghost small" onClick={() => onExport("srt")}>
          双语字幕
        </button>
        <button className="ghost small" onClick={() => onExport("vtt")}>
          WebVTT
        </button>
      </div>

      {exportPath && (
        <div className="export-note">
          <span className="mono">{exportPath}</span>
          <button className="ghost small" onClick={() => onReveal(exportPath)}>
            在访达中显示
          </button>
        </div>
      )}

      {notes ? (
        <article className="notes-card">
          <div className="notes-head">
            <h3>{notes.title ?? "会议纪要"}</h3>
            {notes.final && <span className="pill green">会后完整版</span>}
          </div>
          {notes.summary && <p className="summary">{notes.summary}</p>}

          {conclusions.length > 0 && (
            <div className="notes-block">
              <h4>已经定下的</h4>
              <ul className="check-list">
                {conclusions.map((item, index) => (
                  <li key={`c-${index}`}>
                    <span className="check">✓</span>
                    <span>{item.text}</span>
                  </li>
                ))}
              </ul>
            </div>
          )}

          {todos.length > 0 && (
            <div className="notes-block">
              <h4>待办事项</h4>
              <ul className="todo-list">
                {todos.map((item, index) => (
                  <li key={`t-${index}`} className={item.done ? "done" : ""}>
                    <span className="todo-box">{item.done ? "✓" : ""}</span>
                    <span>{item.text}</span>
                    {item.owner && <span className="pill">{item.owner}</span>}
                    {item.due && <span className="pill warn">{item.due}</span>}
                  </li>
                ))}
              </ul>
            </div>
          )}

          {terms.length > 0 && (
            <div className="notes-block">
              <h4>术语</h4>
              <div className="term-row">
                {terms.map((term) => (
                  <span className="term" key={term.name}>
                    <b>{term.name}</b>
                    {term.note && <span>{term.note}</span>}
                  </span>
                ))}
              </div>
            </div>
          )}
        </article>
      ) : (
        <article className="notes-card empty-note">
          <h3>还没有纪要</h3>
          <p className="muted">
            这场会议只有逐字稿。在设置里配置 AI 服务后，结束会议会自动生成纪要。
          </p>
        </article>
      )}

      <article className="transcript-card">
        <div className="transcript-head">
          <h3>逐字稿</h3>
          <span className="muted">{session.lines.length} 句</span>
        </div>
        {session.lines.length === 0 ? (
          <p className="muted">这场会议还没有识别到语音。</p>
        ) : (
          <ol className="lines">
            {session.lines.map((line) => (
              <li key={line.id} className={line.starred ? "starred" : ""}>
                <div className="line-rail">
                  {session.hasAudio ? (
                    <button
                      className={`line-play ${playingLineId === line.id ? "on" : ""}`}
                      title="从这句开始播放"
                      onClick={() => onPlayLine(line)}
                    >
                      {playingLineId === line.id ? "■" : "▶"}
                    </button>
                  ) : null}
                  <span className="clock">{formatClock(line.t)}</span>
                  <span
                    className={`speaker ${line.speaker === "me" ? "me" : ""}`}
                  >
                    {speakerLabel(line, session)}
                  </span>
                </div>
                <div className="line-text">
                  <p className="src">{line.src}</p>
                  {line.dst && <p className="dst">{line.dst}</p>}
                  {line.fixes && line.fixes.length > 0 && (
                    <span className="pill indigo">词库已纠正</span>
                  )}
                </div>
              </li>
            ))}
          </ol>
        )}
      </article>
    </div>
  );
}
