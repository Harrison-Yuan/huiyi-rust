import { useEffect, useState } from "react";
import { api } from "./api";
import {
  formatClock,
  formatDate,
  formatDuration,
  speakerLabel,
} from "./format";
import type {
  ActivePlayback,
  NoteTemplate,
  Session,
  SessionGroup,
  SessionSummary,
  TranscriptLine,
  VoiceInfo,
} from "./types";

type Filter =
  | { kind: "active" }
  | { kind: "group"; id: string }
  | { kind: "archived" };

interface Props {
  sessions: SessionSummary[];
  groups: SessionGroup[];
  templates: NoteTemplate[];
  selectedId: string | null;
  session: Session | null;
  loading: boolean;
  importing: boolean;
  exportPath: string | null;
  playback: ActivePlayback | null;
  onSelect: (id: string) => void;
  onRefresh: () => void;
  onReloadSession: () => void;
  onCreateDemo: () => void;
  onImport: () => void;
  onCancelImport: () => void;
  onExport: (format: string) => void;
  onReveal: (path: string) => void;
  onPlayLine: (line: TranscriptLine) => void;
  onStopPlay: () => void;
  onError: (message: string) => void;
}

export function RecordsView({
  sessions,
  groups,
  templates,
  selectedId,
  session,
  loading,
  importing,
  exportPath,
  playback,
  onSelect,
  onRefresh,
  onReloadSession,
  onCreateDemo,
  onImport,
  onCancelImport,
  onExport,
  onReveal,
  onPlayLine,
  onStopPlay,
  onError,
}: Props) {
  const [query, setQuery] = useState("");
  const [matches, setMatches] = useState<SessionSummary[] | null>(null);
  const [filter, setFilter] = useState<Filter>({ kind: "active" });
  const [addingGroup, setAddingGroup] = useState(false);
  const [groupName, setGroupName] = useState("");
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [voices, setVoices] = useState<VoiceInfo[]>([]);

  // 搜索要看逐字稿与纪要，交给后台匹配。
  useEffect(() => {
    const text = query.trim();
    if (!text) {
      setMatches(null);
      return;
    }
    const timer = window.setTimeout(() => {
      api
        .searchSessions(text)
        .then(setMatches)
        .catch((reason) => onError(String(reason)));
    }, 250);
    return () => window.clearTimeout(timer);
    // onError 只是转发错误，不需要重新搜索。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query]);

  // 当前会议的发言人（有声音标号时才有内容）。
  useEffect(() => {
    if (!session) {
      setVoices([]);
      return;
    }
    let disposed = false;
    api
      .sessionVoices(session.id)
      .then((list) => {
        if (!disposed) setVoices(list);
      })
      .catch(() => {
        if (!disposed) setVoices([]);
      });
    return () => {
      disposed = true;
    };
  }, [session]);

  const source = matches ?? sessions;
  const selectedSummary = sessions.find((item) => item.id === selectedId);
  const visible = source.filter((item) => {
    if (filter.kind === "archived") return item.archived;
    if (item.archived) return false;
    if (filter.kind === "group") return item.groupId === filter.id;
    return true;
  });

  const createGroup = async () => {
    const name = groupName.trim();
    if (!name) return;
    try {
      await api.createGroup(name);
      setGroupName("");
      setAddingGroup(false);
      onRefresh();
    } catch (reason) {
      onError(String(reason));
    }
  };

  const archive = async (archived: boolean) => {
    if (!session) return;
    try {
      await api.setSessionArchived(session.id, archived);
      onRefresh();
    } catch (reason) {
      onError(String(reason));
    }
  };

  const remove = async () => {
    if (!session) return;
    if (confirmDelete !== session.id) {
      setConfirmDelete(session.id);
      window.setTimeout(() => setConfirmDelete(null), 3000);
      return;
    }
    try {
      await api.deleteSession(session.id);
      setConfirmDelete(null);
      onRefresh();
    } catch (reason) {
      onError(String(reason));
    }
  };

  const moveGroup = async (groupId: string) => {
    if (!session) return;
    try {
      await api.moveSessionGroup(session.id, groupId || null);
      onRefresh();
    } catch (reason) {
      onError(String(reason));
    }
  };

  const setTemplate = async (templateId: string) => {
    if (!session) return;
    try {
      await api.setSessionTemplate(session.id, templateId);
      onReloadSession();
    } catch (reason) {
      onError(String(reason));
    }
  };

  const toggleStar = async (line: TranscriptLine) => {
    if (!session) return;
    try {
      await api.toggleLineStar(session.id, line.id);
      onReloadSession();
    } catch (reason) {
      onError(String(reason));
    }
  };

  const renameVoice = async (voice: number, name: string) => {
    if (!session) return;
    try {
      await api.renameSpeaker(session.id, voice, name);
      onReloadSession();
    } catch (reason) {
      onError(String(reason));
    }
  };

  return (
    <div className="records">
      <header className="page-head">
        <div>
          <h1>会议记录</h1>
          <p className="muted">
            {sessions.length > 0
              ? `本机共 ${sessions.length} 场会议 · 把音频/视频拖进窗口也能导入`
              : "本机还没有会议 · 把音频/视频拖进窗口就能导入"}
          </p>
        </div>
        <div className="head-actions">
          <button className="ghost" onClick={onRefresh} disabled={loading}>
            刷新
          </button>
          {importing ? (
            <button className="ghost" onClick={onCancelImport}>
              取消导入
            </button>
          ) : (
            <button className="ghost" onClick={onImport}>
              导入音视频
            </button>
          )}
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
            {importing ? (
              <button className="ghost" onClick={onCancelImport}>
                取消导入
              </button>
            ) : (
              <button className="primary" onClick={onImport}>
                导入音视频
              </button>
            )}
            <button className="ghost" onClick={onCreateDemo}>
              创建一场示例会议
            </button>
          </div>
        </section>
      ) : (
        <div className="records-body">
          <aside className="session-list">
            <input
              className="search-input"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="搜索标题、逐字稿、纪要"
              spellCheck={false}
            />

            <div className="filter-row">
              <button
                className={`chip ${filter.kind === "active" ? "on" : ""}`}
                onClick={() => setFilter({ kind: "active" })}
              >
                全部
              </button>
              {groups.map((group) => (
                <button
                  key={group.id}
                  className={`chip ${
                    filter.kind === "group" && filter.id === group.id
                      ? "on"
                      : ""
                  }`}
                  onClick={() => setFilter({ kind: "group", id: group.id })}
                >
                  {group.name}
                </button>
              ))}
              <button
                className={`chip ${filter.kind === "archived" ? "on" : ""}`}
                onClick={() => setFilter({ kind: "archived" })}
              >
                已归档
              </button>
              <button
                className="chip add"
                onClick={() => setAddingGroup((open) => !open)}
              >
                + 分组
              </button>
            </div>

            {addingGroup && (
              <div className="group-add">
                <input
                  value={groupName}
                  onChange={(event) => setGroupName(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void createGroup();
                    if (event.key === "Escape") setAddingGroup(false);
                  }}
                  placeholder="分组名，回车创建"
                  autoFocus
                />
              </div>
            )}

            {visible.length === 0 ? (
              <p className="muted list-empty">
                {matches ? "没有匹配的会议" : "这里还没有会议"}
              </p>
            ) : (
              visible.map((item) => (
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
                    {item.starredCount > 0 && (
                      <span className="pill warn">★ {item.starredCount}</span>
                    )}
                    {item.hasNotes && (
                      <span className="pill indigo">有纪要</span>
                    )}
                    {item.hasAudio && (
                      <span className="pill green">有录音</span>
                    )}
                    {item.archived && <span className="pill">已归档</span>}
                    {item.groupId && (
                      <span className="pill">
                        {groups.find((group) => group.id === item.groupId)
                          ?.name ?? "分组"}
                      </span>
                    )}
                  </span>
                </button>
              ))
            )}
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
                groups={groups}
                templates={templates}
                voices={voices}
                groupId={selectedSummary?.groupId ?? null}
                archived={selectedSummary?.archived ?? false}
                exportPath={exportPath}
                playback={playback}
                confirmDelete={confirmDelete === session.id}
                onExport={onExport}
                onReveal={onReveal}
                onPlayLine={onPlayLine}
                onStopPlay={onStopPlay}
                onArchive={() =>
                  void archive(!(selectedSummary?.archived ?? false))
                }
                onDelete={() => void remove()}
                onMoveGroup={(groupId) => void moveGroup(groupId)}
                onSetTemplate={(templateId) => void setTemplate(templateId)}
                onToggleStar={(line) => void toggleStar(line)}
                onRenameVoice={(voice, name) => void renameVoice(voice, name)}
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
  groups,
  templates,
  voices,
  groupId,
  archived,
  exportPath,
  playback,
  confirmDelete,
  onExport,
  onReveal,
  onPlayLine,
  onStopPlay,
  onArchive,
  onDelete,
  onMoveGroup,
  onSetTemplate,
  onToggleStar,
  onRenameVoice,
}: {
  session: Session;
  groups: SessionGroup[];
  templates: NoteTemplate[];
  voices: VoiceInfo[];
  groupId: string | null;
  archived: boolean;
  exportPath: string | null;
  playback: ActivePlayback | null;
  confirmDelete: boolean;
  onExport: (format: string) => void;
  onReveal: (path: string) => void;
  onPlayLine: (line: TranscriptLine) => void;
  onStopPlay: () => void;
  onArchive: () => void;
  onDelete: () => void;
  onMoveGroup: (groupId: string) => void;
  onSetTemplate: (templateId: string) => void;
  onToggleStar: (line: TranscriptLine) => void;
  onRenameVoice: (voice: number, name: string) => void;
}) {
  const notes = session.notes;
  const conclusions = notes?.conclusions ?? [];
  const todos = notes?.todos ?? [];
  const terms = notes?.terms ?? [];
  const sections = notes?.sections ?? [];
  const [draftTemplate, setDraftTemplate] = useState("");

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

      <div className="detail-actions">
        <select
          value={groupId ?? ""}
          onChange={(event) => onMoveGroup(event.target.value)}
          title="移动到分组"
        >
          <option value="">未分组</option>
          {groups.map((group) => (
            <option key={group.id} value={group.id}>
              {group.name}
            </option>
          ))}
        </select>

        <select
          value={draftTemplate || session.templateId || ""}
          onChange={(event) => {
            setDraftTemplate(event.target.value);
            onSetTemplate(event.target.value);
          }}
          title="这场会议用的纪要模板"
        >
          <option value="" disabled>
            选择纪要模板
          </option>
          {templates.map((template) => (
            <option key={template.id} value={template.id}>
              {template.category
                ? `${template.category} · ${template.name}`
                : template.name}
            </option>
          ))}
        </select>

        <button className="ghost small" onClick={onArchive}>
          {archived ? "恢复" : "归档"}
        </button>
        <button
          className={`ghost small ${confirmDelete ? "danger" : ""}`}
          onClick={onDelete}
        >
          {confirmDelete ? "再点一次永久删除" : "删除"}
        </button>
      </div>

      <div className="export-row">
        <button className="ghost small" onClick={() => onExport("md")}>
          导出 Markdown
        </button>
        <button className="ghost small" onClick={() => onExport("html")}>
          分享页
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

      {voices.length > 0 && (
        <article className="notes-card">
          <div className="notes-head">
            <h3>发言人</h3>
            <span className="muted">{voices.length} 个声音</span>
          </div>
          <div className="voice-list">
            {voices.map((voice) => (
              <div className="voice-row" key={voice.voice}>
                <span className="speaker">
                  {voice.number ? `发言人 ${voice.number}` : "未编号"}
                </span>
                <span className="muted">
                  {voice.lines} 句
                  {!voice.name && voice.guess ? ` · AI 猜：${voice.guess}` : ""}
                </span>
                <VoiceNameInput
                  value={voice.name}
                  placeholder={voice.guess ?? `${voice.voice} 号声音`}
                  onSave={(name) => onRenameVoice(voice.voice, name)}
                />
              </div>
            ))}
          </div>
        </article>
      )}

      {notes ? (
        <article className="notes-card">
          <div className="notes-head">
            <h3>{notes.title ?? "会议纪要"}</h3>
            {notes.final && <span className="pill green">会后完整版</span>}
          </div>
          {notes.summary && <p className="summary">{notes.summary}</p>}

          {sections.map((section) => (
            <div className="notes-block" key={section.key}>
              <h4>{section.title}</h4>
              <ul
                className={
                  section.style === "todo" ? "todo-list" : "check-list"
                }
              >
                {section.items.map((item, index) => (
                  <li key={`${section.key}-${index}`}>
                    <span className="check">
                      {section.style === "warn"
                        ? "!"
                        : section.style === "todo"
                          ? "·"
                          : "✓"}
                    </span>
                    <span>{item.text}</span>
                    {item.owner && <span className="pill">{item.owner}</span>}
                    {item.due && <span className="pill warn">{item.due}</span>}
                  </li>
                ))}
              </ul>
            </div>
          ))}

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
            {session.lines.map((line) => {
              const active = playback?.lineId === line.id;
              const percent =
                active && playback && playback.durationSeconds > 0
                  ? Math.min(
                      100,
                      (playback.positionSeconds / playback.durationSeconds) * 100,
                    )
                  : 0;
              return (
                <li key={line.id} className={line.starred ? "starred" : ""}>
                  <div className="line-rail">
                    {session.hasAudio ? (
                      <button
                        className={`line-play ${active ? "on" : ""}`}
                        title={
                          active
                            ? playback?.paused
                              ? "继续播放"
                              : "暂停播放"
                            : "从这句开始播放"
                        }
                        onClick={() => onPlayLine(line)}
                      >
                        {active ? (playback?.paused ? "▶" : "❚❚") : "▶"}
                      </button>
                    ) : null}
                    <span className="clock">{formatClock(line.t)}</span>
                    <span
                      className={`speaker ${line.speaker === "me" ? "me" : ""}`}
                    >
                      {speakerLabel(line, session)}
                    </span>
                    <button
                      className={`line-star ${line.starred ? "on" : ""}`}
                      title={line.starred ? "取消标星" : "标星"}
                      onClick={() => onToggleStar(line)}
                    >
                      {line.starred ? "★" : "☆"}
                    </button>
                  </div>
                  <div className="line-text">
                    <p className="src">{line.src}</p>
                    {line.dst && <p className="dst">{line.dst}</p>}
                    {line.fixes && line.fixes.length > 0 && (
                      <span className="pill indigo">词库已纠正</span>
                    )}
                    {active && playback && (
                      <div className="line-progress">
                        <span className="track">
                          <span
                            className="fill"
                            style={{ width: `${percent}%` }}
                          />
                        </span>
                        <span className="clock">
                          {formatClock(playback.positionSeconds)} /{" "}
                          {formatClock(playback.durationSeconds)}
                        </span>
                        <button
                          className="line-stop"
                          title="停止播放"
                          onClick={onStopPlay}
                        >
                          ■
                        </button>
                      </div>
                    )}
                  </div>
                </li>
              );
            })}
          </ol>
        )}
      </article>
    </div>
  );
}

function VoiceNameInput({
  value,
  placeholder,
  onSave,
}: {
  value: string;
  placeholder: string;
  onSave: (name: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    if (draft.trim() !== value.trim()) onSave(draft.trim());
  };
  return (
    <input
      className="voice-name"
      value={draft}
      placeholder={placeholder}
      spellCheck={false}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === "Enter") {
          commit();
          (event.target as HTMLInputElement).blur();
        }
      }}
    />
  );
}
