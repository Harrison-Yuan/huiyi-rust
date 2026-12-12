import { useEffect, useState } from "react";
import { api } from "./api";
import { formatDate } from "./format";
import type { TodoEntry } from "./types";

interface Props {
  onError: (message: string) => void;
  onMessage: (message: string) => void;
  onOpenSession: (id: string) => void;
}

export function TodoView({ onError, onMessage, onOpenSession }: Props) {
  const [todos, setTodos] = useState<TodoEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [onlyOpen, setOnlyOpen] = useState(true);
  const [exported, setExported] = useState<string | null>(null);

  const load = async () => {
    setLoading(true);
    try {
      setTodos(await api.listTodos());
    } catch (reason) {
      onError(String(reason));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
    // 只在进入页面时加载一次；刷新按钮和勾选会自己更新。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const toggle = async (entry: TodoEntry) => {
    try {
      await api.setTodoDone(entry.sessionId, entry.index, !entry.done);
      setTodos((previous) =>
        previous.map((item) =>
          item.sessionId === entry.sessionId && item.index === entry.index
            ? { ...item, done: !entry.done }
            : item,
        ),
      );
    } catch (reason) {
      onError(String(reason));
    }
  };

  const exportIcs = async () => {
    try {
      const result = await api.exportTodos();
      setExported(result.path);
      onMessage("待办已导出到下载文件夹");
    } catch (reason) {
      onError(String(reason));
    }
  };

  const visible = onlyOpen ? todos.filter((entry) => !entry.done) : todos;
  const openCount = todos.filter((entry) => !entry.done).length;

  return (
    <div className="todos">
      <header className="page-head">
        <div>
          <h1>待办中心</h1>
          <p className="muted">
            {todos.length > 0
              ? `${openCount} 条待办未完成，共 ${todos.length} 条`
              : "会议纪要里的待办会汇总到这里"}
          </p>
        </div>
        <div className="head-actions">
          <div className="segmented" role="tablist" aria-label="筛选待办">
            <button
              className={onlyOpen ? "active" : ""}
              role="tab"
              aria-selected={onlyOpen}
              onClick={() => setOnlyOpen(true)}
            >
              未完成
            </button>
            <button
              className={!onlyOpen ? "active" : ""}
              role="tab"
              aria-selected={!onlyOpen}
              onClick={() => setOnlyOpen(false)}
            >
              全部
            </button>
          </div>
          <button className="ghost" onClick={() => void load()} disabled={loading}>
            刷新
          </button>
          <button className="primary" onClick={() => void exportIcs()} disabled={openCount === 0}>
            导出日历
          </button>
        </div>
      </header>

      {exported && (
        <div className="export-note">
          <span className="mono">{exported}</span>
          <button
            className="ghost small"
            onClick={() =>
              api.revealPath(exported).catch((reason) => onError(String(reason)))
            }
          >
            在访达中显示
          </button>
        </div>
      )}

      {visible.length === 0 ? (
        <section className="empty-card">
          <div className="empty-mark">✓</div>
          <h2>{todos.length === 0 ? "还没有待办" : "都完成了"}</h2>
          <p className="muted">
            {todos.length === 0
              ? "生成会议纪要后，里面的待办会自动汇总到这里，可以勾选完成。"
              : "取消勾选可以恢复已完成的待办。"}
          </p>
        </section>
      ) : (
        <ul className="todo-center">
          {visible.map((entry) => (
            <li
              key={`${entry.sessionId}-${entry.index}`}
              className={entry.done ? "done" : ""}
            >
              <button
                className={`todo-toggle ${entry.done ? "on" : ""}`}
                onClick={() => void toggle(entry)}
                title={entry.done ? "标记为未完成" : "标记为完成"}
              >
                {entry.done ? "✓" : ""}
              </button>
              <div className="todo-body">
                <p className="todo-text">{entry.text}</p>
                <div className="todo-meta">
                  {entry.owner && <span className="pill">{entry.owner}</span>}
                  {entry.due && <span className="pill warn">截止 {entry.due}</span>}
                  <button
                    className="link-button"
                    onClick={() => onOpenSession(entry.sessionId)}
                    title="打开这场会议"
                  >
                    {entry.sessionTitle} · {formatDate(entry.startedAt)}
                  </button>
                </div>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
