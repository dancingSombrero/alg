// Scales of the profile chart: altitude on the left axis, speed on the right,
// with the speed ticks on the altitude gridlines.

/** The smallest step `m × 10^k` at least `raw`, for `m` in `steps`. */
export function niceStep(raw: number, steps: number[] = [1, 2, 2.5, 5]): number {
  const p = 10 ** Math.floor(Math.log10(Math.max(raw, 1e-9)));
  for (const m of steps) if (m * p >= raw) return m * p;
  return 10 * p;
}

/** Speed steps: 150 and 300 kt read well too, and fill the chart better. */
const SPEED_STEPS = [1, 1.5, 2, 2.5, 3, 5];

/** Altitude ticks, and the speed value at each, so speed ticks sit on the
 * altitude gridlines: tick `j` is `j × altStep` ft and `j × speedStep` kt. */
export function sharedTicks(altHi: number, speedHi: number) {
  // About five gridlines.
  const altStep = niceStep(altHi / 5);
  const n = Math.max(1, Math.floor(altHi / altStep));
  const speedStep = niceStep(speedHi / (altHi / altStep), SPEED_STEPS);
  const ticks = Array.from({ length: n + 1 }, (_, j) => j * altStep);
  return { altStep, speedStep, ticks, toAlt: (kt: number) => (kt / speedStep) * altStep };
}
