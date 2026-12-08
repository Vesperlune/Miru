export interface TextSegment {
  text: string;
  highlight: boolean;
}

export function splitHighlightSegments(
  text: string,
  ranges: [number, number][]
): TextSegment[] {
  const chars = Array.from(text);
  if (!ranges || ranges.length === 0) {
    return [{ text, highlight: false }];
  }

  const out: TextSegment[] = [];
  let cursor = 0;
  for (const [rawStart, rawEnd] of ranges) {
    const start = Math.max(cursor, Math.min(rawStart, chars.length));
    const end = Math.max(start, Math.min(rawEnd, chars.length));
    if (start > cursor) {
      out.push({
        text: chars.slice(cursor, start).join(""),
        highlight: false,
      });
    }
    if (end > start) {
      out.push({
        text: chars.slice(start, end).join(""),
        highlight: true,
      });
    }
    cursor = end;
  }
  if (cursor < chars.length) {
    out.push({
      text: chars.slice(cursor).join(""),
      highlight: false,
    });
  }
  return out;
}

export function splitQueryMatchSegments(
  text: string,
  query: string
): TextSegment[] {
  const tokens = query
    .trim()
    .split(/\s+/)
    .filter((t) => t.length > 0 && !t.includes(":") && !t.startsWith("*"));
  if (tokens.length === 0) {
    return [{ text, highlight: false }];
  }
  const lower = text.toLowerCase();
  const ranges: [number, number][] = [];
  for (const tok of tokens) {
    const tLow = tok.toLowerCase();
    const byteIdx = lower.indexOf(tLow);
    if (byteIdx !== -1) {
      const start = Array.from(text.slice(0, byteIdx)).length;
      const len = Array.from(tok).length;
      ranges.push([start, start + len]);
    }
  }
  ranges.sort((a, b) => a[0] - b[0]);
  return splitHighlightSegments(text, ranges);
}

export function formatBytes(bytes: number | null): string {
  if (bytes === null || bytes === undefined) return "文件夹";
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(kb >= 100 ? 0 : 1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(mb >= 100 ? 0 : 1)} MB`;
  const gb = mb / 1024;
  return `${gb.toFixed(2)} GB`;
}

export function formatRelativeTime(ms: number | null): string {
  if (ms === null || ms === undefined) return "";
  const date = new Date(ms);
  const now = new Date();
  const todayStart = new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate()
  ).getTime();
  const yesterdayStart = todayStart - 86_400_000;

  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");

  if (ms >= todayStart) {
    return `今天 ${hh}:${mm}`;
  }
  if (ms >= yesterdayStart) {
    return `昨天 ${hh}:${mm}`;
  }
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, "0");
  const d = String(date.getDate()).padStart(2, "0");
  return y === now.getFullYear() ? `${m}-${d}` : `${y}-${m}-${d}`;
}

export function compactPath(path: string): string {
  if (path.length <= 56) return path;
  const parts = path.split("\\").filter(Boolean);
  if (parts.length <= 3) return path;
  return `${parts[0]}\\${parts[1]}\\…\\${parts[parts.length - 1]}`;
}
