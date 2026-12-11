// Status words and icons (as on the report page), and a row's tooltip.

import type { Status } from "../tauri";
import type { RowState } from "./state";

export const STATUS: Record<Status, { icon: string; word: (n: number) => string }> = {
  green: { icon: "●", word: () => "No warnings" },
  amber: { icon: "▲", word: (n) => `${n} warning${n === 1 ? "" : "s"}` },
  red: { icon: "■", word: () => "No data" },
  error: { icon: "✕", word: () => "Retrieval failed" },
};

function mb(bytes: number) {
  return bytes >= 1e5 ? ` · ${(bytes / 1e6).toFixed(1)} MB` : "";
}

/** The tooltip: the stage while running; the summary and warnings when done. */
export function tooltip(row: RowState): string {
  const r = row.result;
  if (r) {
    const lines = [`${STATUS[r.status].word(r.warnings.length)}: ${r.summary}`];
    for (const w of r.warnings) lines.push(`• ${w.text}`);
    return lines.join("\n");
  }
  if (row.progress) return `${row.progress.text}${mb(row.progress.bytes)}`;
  return "Not generated yet";
}
