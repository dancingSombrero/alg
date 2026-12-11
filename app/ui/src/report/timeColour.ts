// The time colour scale shared by the map track and the altitude profile: one
// hue (blue), light to dark over the window (dataviz reference ramp, steps
// 300–700; the lightest step stays visible on map tiles and white paper).

const RAMP = [
  "#6aabf1",
  "#519ced",
  "#338ced",
  "#257de0",
  "#2370cd",
  "#1b64be",
  "#1757ac",
  "#0f4a96",
  "#0e3d7e",
];

function rgb(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

const STOPS = RAMP.map(rgb);

/** The colour at fraction `f` (0–1, clamped) of the ramp. */
export function rampAt(f: number): string {
  const x = Math.min(1, Math.max(0, Number.isFinite(f) ? f : 0)) * (STOPS.length - 1);
  const i = Math.min(STOPS.length - 2, Math.floor(x));
  const k = x - i;
  const a = STOPS[i]!;
  const b = STOPS[i + 1]!;
  const c = a.map((v, j) => Math.round(v + (b[j]! - v) * k));
  return `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

/** A colour function over time `[start, end]` (ms). */
export function timeColour(start: number, end: number): (ms: number) => string {
  const span = Math.max(1, end - start);
  return (ms) => rampAt((ms - start) / span);
}

/** CSS gradient of the ramp, left to right. */
export const RAMP_GRADIENT = `linear-gradient(to right, ${RAMP.join(", ")})`;
