// Splitting a window's series into drawable runs: a run ends at a leg change
// or at a gap between points longer than BREAK_MS.

import type { Series, Tick } from "./model";

/** Points further apart than this are not joined by a line (5 min). */
export const BREAK_MS = 5 * 60 * 1000;

/** `[first, last]` index ranges (inclusive) of continuous runs. */
export function runs(s: Series): [number, number][] {
  const out: [number, number][] = [];
  let start = 0;
  for (let i = 1; i <= s.t.length; i++) {
    const brk = i === s.t.length || s.leg[i] !== s.leg[i - 1] || s.t[i]! - s.t[i - 1]! > BREAK_MS;
    if (brk) {
      if (s.t.length > 0) out.push([start, i - 1]);
      start = i;
    }
  }
  return out;
}

/** Index pairs `[i, i + 1]` joined across a break inside a leg (shown dashed on the map). */
export function breaks(s: Series): [number, number][] {
  const out: [number, number][] = [];
  for (let i = 1; i < s.t.length; i++) {
    if (s.leg[i] === s.leg[i - 1] && s.t[i]! - s.t[i - 1]! > BREAK_MS) out.push([i - 1, i]);
  }
  return out;
}

/** Index of the last point at or before `ms`, or -1. */
export function indexAt(s: Series, ms: number): number {
  let lo = 0;
  let hi = s.t.length - 1;
  let ans = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (s.t[mid]! <= ms) {
      ans = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return ans;
}

/** The position at `ms`, interpolated, or null when no run covers it. */
export function positionAt(s: Series, ms: number): [number, number] | null {
  const i = indexAt(s, ms);
  if (i < 0 || i >= s.t.length) return null;
  if (s.t[i] === ms) return [s.lat[i]!, s.lon[i]!];
  const j = i + 1;
  if (j >= s.t.length || s.leg[j] !== s.leg[i] || s.t[j]! - s.t[i]! > BREAK_MS) return null;
  const k = (ms - s.t[i]!) / (s.t[j]! - s.t[i]!);
  return [s.lat[i]! + (s.lat[j]! - s.lat[i]!) * k, s.lon[i]! + (s.lon[j]! - s.lon[i]!) * k];
}

/** A tick's axis label: the time, with the date beneath where it shows. */
export function tickText(t: Tick): string {
  return t.date ? `${t.label}\n${t.date}` : t.label;
}
