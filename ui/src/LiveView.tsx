import { useState } from "react";
import { voiceNumbersFromLines } from "./format";
import {
  counterpartLanguage,
  languageLabel,
  LANGUAGES,
  sameSpokenLanguage,
} from "./languages";
import { ModelDownloadRow } from "./ModelDownloadRow";
import type {
  MeetingMode,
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
  /** 会议形式：线上分电脑 / 麦克风，线下多人共麦按声音分人。 */
  mode: MeetingMode;
  onModeChange: (mode: MeetingMode) => void;
  /** 会中滚动生成的纪要；还没生成时为 null。 */
  notes: MeetingNotes | null;
  partials: PartialLine[];
  /** 已经插进这场会议的截图，`url` 是 data URL。 */
  snapshots: Array<{ id: string; t: number; url: string }>;
  snapshotBusy: boolean;
  /** 当前识别模型；没下载时直接在面板里给出下载入口。 */
  model: string;
  modelMissing: boolean;
  /** 后台下载进度（可能是在首次引导里发起的）。 */
  modelDownload: { model: string; downloaded: number; total: number } | null;
  modelNote: string | null;
  onDownloadModel: (model: string) => void;
  onCancelModelDownload: (model: string) => void;
  /** 字幕翻译：把我听到的译成我的语言。 */
  translationOn: boolean;
  target: string;
  /** 同声传译：把我说的话译成对方语言。 */
  speakTarget: string;
  speakEnabled: boolean;
  /** 系统首选语言，把「跟随系统」显示成具体语言。 */
  systemLanguage: string;
  /** 没装虚拟声卡时，同传译文进不了会议软件，只能在面板里提示。 */
  virtualMicReady: boolean;
  onTranslationChange: (enabled: boolean) => void;
  onTargetChange: (code: string) => void;
  onSpeakTargetChange: (code: string) => void;
  onToggleSpeak: (enabled: boolean) => void;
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
  mode,
  onModeChange,
  notes,
  partials,
  snapshots,
  snapshotBusy,
  model,
  modelMissing,
  modelDownload,
  modelNote,
  onDownloadModel,
  onCancelModelDownload,
  translationOn,
  target,
  speakTarget,
  speakEnabled,
  systemLanguage,
  virtualMicReady,
  onTranslationChange,
  onTargetChange,
  onSpeakTargetChange,
  onToggleSpeak,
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
  const room = mode === "Room";
  const [tab, setTab] = useState<"transcript" | "notes">("transcript");
  const numbers = room ? voiceNumbersFromLines(lines, null) : null;

  /** 线下会议按声纹编号，线上会议还是「麦克风 / 电脑」。 */
  const tagOf = (line: TranscriptLine): { text: string; tone: string } => {
    if (!room) {
      return line.speaker === "me"
        ? { text: "麦克风", tone: "me" }
        : { text: "电脑", tone: "them" };
    }
    const number = line.voice == null ? undefined : numbers?.get(line.voice);
    return { text: number ? `发言人 ${number}` : "发言人", tone: "them" };
  };

  return (
    <section className="live">
      <header className="live-head">
        <div>
          <p className="live-eyebrow">实时面板</p>
          <h1>{active ? "正在收听" : "准备好，就开始"}</h1>
          <p className="live-sub">
            {active
              ? room
                ? "麦克风里的每个人按声音分开，逐字稿实时写入会议记录。"
                : "电脑里的声音和麦克风会分别识别，逐字稿实时写入会议记录。"
              : "电脑里播放的声音和你的麦克风会一起听，结束后自动生成纪要与待办。"}
          </p>
        </div>
        <div className="live-status">
          <span
            className={`live-dot ${running ? "on" : paused ? "paused" : ""}`}
          />
          <span>{running ? "收听中" : paused ? "已暂停" : "待机"}</span>
          {active && room && <span className="live-mode-tag">线下多人</span>}
          {active && <b className="live-clock">{clock(elapsed)}</b>}
        </div>
      </header>

      {error && (
        <div className="banner error live-banner">
          <span>{error}</span>
          <button onClick={onDismissError}>关闭</button>
        </div>
      )}

      {!active && modelMissing && (
        <section className="card live-model">
          <div>
            <h2>先下载识别模型</h2>
            <p className="muted">
              逐字稿在本机识别，第一次用需要先下载模型；下载完就能开始会议，之后不用再等。
            </p>
          </div>
          <ModelDownloadRow
            model={model}
            progress={
              modelDownload?.model === model ? modelDownload : null
            }
            downloading={modelDownload?.model === model}
            note={modelNote}
            onDownload={onDownloadModel}
            onCancel={onCancelModelDownload}
          />
        </section>
      )}

      {!active && lines.length === 0 ? (
        <div className="live-hero">
          <div className="segmented" role="group" aria-label="会议形式">
            <button
              type="button"
              className={mode === "Online" ? "active" : ""}
              onClick={() => onModeChange("Online")}
            >
              线上会议
            </button>
            <button
              type="button"
              className={mode === "Room" ? "active" : ""}
              onClick={() => onModeChange("Room")}
            >
              线下多人
            </button>
          </div>
          <p className="live-mode-hint">
            {room
              ? "大家共用一支麦克风：按声音区分发言人，不采集电脑声音。"
              : "线上会议：电脑里的声音算「对方」，麦克风里的你算「我」。"}
          </p>
          <button
            className="live-start"
            disabled={busy || modelMissing}
            onClick={onStart}
          >
            {modelMissing
              ? "先下载识别模型"
              : busy
                ? "正在加载识别模型…"
                : "开始会议"}
          </button>
        </div>
      ) : active ? (
        <div className="live-controls">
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
        </div>
      ) : null}

      <TranslationBar
        active={active}
        translationOn={translationOn}
        target={target}
        speakTarget={speakTarget}
        speakEnabled={speakEnabled}
        systemLanguage={systemLanguage}
        virtualMicReady={virtualMicReady}
        onTranslationChange={onTranslationChange}
        onTargetChange={onTargetChange}
        onSpeakTargetChange={onSpeakTargetChange}
        onToggleSpeak={onToggleSpeak}
      />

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

      {(active || lines.length > 0) && (
        <>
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
              {lines.map((line) => {
                const tag = tagOf(line);
                return (
                  <li key={line.id} className="live-line">
                    <span className="live-time">{clock(line.t)}</span>
                    <span className={`live-tag ${tag.tone}`}>{tag.text}</span>
                    <p>{line.src}</p>
                    {line.dst && <p className="live-dst">{line.dst}</p>}
                  </li>
                );
              })}
              {partials.map((partial) => (
                <li
                  key={`partial-${partial.source}`}
                  className="live-line partial"
                >
                  <span className="live-time">{clock(partial.start)}</span>
                  <span
                    className={`live-tag ${
                      room || partial.source !== "mic" ? "them" : "me"
                    }`}
                  >
                    {room
                      ? "说话中"
                      : partial.source === "mic"
                        ? "麦克风"
                        : "电脑"}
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
        </>
      )}
    </section>
  );
}

/// 翻译控制条：两个方向各一行，待机和会中都摆在实时面板里。
function TranslationBar({
  active,
  translationOn,
  target,
  speakTarget,
  speakEnabled,
  systemLanguage,
  virtualMicReady,
  onTranslationChange,
  onTargetChange,
  onSpeakTargetChange,
  onToggleSpeak,
}: {
  active: boolean;
  translationOn: boolean;
  target: string;
  speakTarget: string;
  speakEnabled: boolean;
  systemLanguage: string;
  virtualMicReady: boolean;
  onTranslationChange: (enabled: boolean) => void;
  onTargetChange: (code: string) => void;
  onSpeakTargetChange: (code: string) => void;
  onToggleSpeak: (enabled: boolean) => void;
}) {
  const theirLanguage =
    speakTarget === "auto" ? counterpartLanguage(systemLanguage) : speakTarget;
  const notes: string[] = [];
  if (!virtualMicReady) {
    notes.push(
      "同传需要虚拟声卡（BlackHole）：装好后会议软件才听得到译文，安装入口在「设置 → 设备与权限」。",
    );
  }
  if (sameSpokenLanguage(theirLanguage, systemLanguage)) {
    notes.push("同传目标语言和你的语言相同，对方听到的还是原文；换一门对方语言。");
  }
  if (active) {
    notes.push("会中改语言只影响之后的新句子。");
  }
  return (
    <section className="translate-bar" aria-label="翻译">
      <div className="translate-row">
        <span className="translate-what">
          <b>对方说的</b>
          <small>译成我的语言</small>
        </span>
        <select
          className="translate-pick"
          aria-label="字幕译成"
          value={target}
          onChange={(event) => onTargetChange(event.target.value)}
        >
          <option value="auto">跟随系统 · {languageLabel(systemLanguage)}</option>
          {LANGUAGES.map((language) => (
            <option key={language.code} value={language.code}>
              {language.label}
            </option>
          ))}
        </select>
        <label className="translate-switch">
          <input
            className="switch"
            type="checkbox"
            checked={translationOn}
            onChange={(event) => onTranslationChange(event.target.checked)}
          />
          <span>{translationOn ? "字幕翻译" : "只记原文"}</span>
        </label>
      </div>

      <div className="translate-row">
        <span className="translate-what">
          <b>我说的</b>
          <small>按住右 ⌥ 说</small>
        </span>
        <select
          className="translate-pick"
          aria-label="同传译成"
          value={speakTarget}
          onChange={(event) => onSpeakTargetChange(event.target.value)}
        >
          <option value="auto">
            自动 · {languageLabel(counterpartLanguage(systemLanguage))}
          </option>
          {LANGUAGES.map((language) => (
            <option key={language.code} value={language.code}>
              {language.label}
            </option>
          ))}
        </select>
        <label className={`translate-switch ${virtualMicReady ? "" : "off"}`}>
          <input
            className="switch"
            type="checkbox"
            checked={speakEnabled}
            disabled={!virtualMicReady}
            onChange={(event) => onToggleSpeak(event.target.checked)}
          />
          <span>{speakEnabled ? "同传开" : "同传关"}</span>
        </label>
      </div>

      {notes.map((note) => (
        <p className="translate-note" key={note}>
          {note}
        </p>
      ))}
    </section>
  );
}
