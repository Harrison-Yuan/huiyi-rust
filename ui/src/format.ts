import type { Session, TranscriptLine } from "./types";

export function formatClock(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const minutes = Math.floor(total / 60);
  const rest = total % 60;
  return `${String(minutes).padStart(2, "0")}:${String(rest).padStart(2, "0")}`;
}

export function formatDuration(seconds: number): string {
  const total = Math.max(0, Math.round(seconds));
  if (total < 60) return `${total} 秒`;
  const minutes = Math.floor(total / 60);
  const hours = Math.floor(minutes / 60);
  if (hours > 0) {
    const rest = minutes % 60;
    return rest > 0 ? `${hours} 小时 ${rest} 分` : `${hours} 小时`;
  }
  return `${minutes} 分`;
}

export function formatDate(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleString("zh-CN", {
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** 一行够长，能用来判断是谁在说：三个词或四个汉字。 */
function substantive(text: string): boolean {
  const words = text.split(/\s+/).filter((word) => /[a-zA-Z]/.test(word)).length;
  if (words >= 3) return true;
  return (text.match(/[\u3040-\u30ff\u4e00-\u9fff\uac00-\ud7af]/g) ?? []).length >= 4;
}

/** 声音编号（从 1 开始），与 Rust 侧 `speakers::voice_numbers` 一致。 */
export function voiceNumbers(session: Session | null): Map<number, number> {
  return voiceNumbersFromLines(session?.lines ?? [], session?.voiceNames ?? null);
}

/** 会中逐字稿还没有 Session 时也按同一套规则编号。 */
export function voiceNumbersFromLines(
  lines: TranscriptLine[],
  voiceNames: Record<string, string> | null | undefined,
): Map<number, number> {
  const counts = new Map<number, number>();
  const firstSeen = new Map<number, number>();
  const reached = new Map<number, number>();
  lines.forEach((line, index) => {
    if (line.speaker !== "them" || line.voice == null) return;
    if (!firstSeen.has(line.voice)) firstSeen.set(line.voice, index);
    if (!substantive(line.src)) return;
    const seen = (counts.get(line.voice) ?? 0) + 1;
    counts.set(line.voice, seen);
    if (seen === 2) reached.set(line.voice, index);
  });
  const named = voiceNames ?? {};
  firstSeen.forEach((index, voice) => {
    if (!reached.has(voice) && (named[String(voice)] ?? "").trim()) {
      reached.set(voice, index);
    }
  });
  const ordered = [...reached.entries()].sort((a, b) => a[1] - b[1]);
  return new Map(ordered.map(([voice], position) => [voice, position + 1]));
}

export function speakerLabel(line: TranscriptLine, session: Session | null): string {
  if (line.speaker === "me") return "你";
  // 线下会议里没有「对方」这个角色，认不出的声音就叫发言人。
  const unknown = session?.mode === "Room" ? "发言人" : "对方";
  if (line.voice == null) return unknown;
  const numbers = voiceNumbers(session);
  const number = numbers.get(line.voice);
  if (number == null) return unknown;

  const key = String(line.voice);
  const name =
    (session?.voiceNames?.[key] ?? "").trim() ||
    (session?.voiceGuesses?.[key]?.name ?? "").trim();
  const mode = session?.speakerDisplay ?? "Name";
  const numberLabel = `发言人 ${number}`;
  if (mode === "NumberOnly") return numberLabel;
  if (mode === "NameWithNumber") return name ? `${name}（${numberLabel}）` : numberLabel;
  return name || numberLabel;
}
