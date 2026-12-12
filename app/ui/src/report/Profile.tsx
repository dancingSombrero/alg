// The profile: altitude above, speed below, on one shared time axis (the
// window, with the map's ticks). Two panels rather than two y-axes on one.
// Barometric altitude is coloured by time like the map track; geometric
// altitude is dotted. Ground speed is solid, IAS dotted.

import { useEffect, useRef } from "react";
import * as Plot from "@observablehq/plot";
import type { WindowReport } from "./model";
import { runs, tickText } from "./segments";
import { timeColour } from "./timeColour";
import { waitFor } from "./ready";

const INK = "#191919";
const INK_2 = "#666666";
const GAP_FILL = "#ececec";
const GROUND = "#9a9a9a";

interface Row {
  t: Date;
  run: number;
  baro: number | null;
  geom: number | null;
  gs: number | null;
  ias: number | null;
  airborne: boolean;
}

function rows(w: WindowReport): Row[] {
  const s = w.series;
  const out: Row[] = [];
  runs(s).forEach(([a, b], run) => {
    for (let i = a; i <= b; i++) {
      out.push({
        t: new Date(s.t[i]!),
        run,
        baro: s.alt_baro[i] ?? null,
        geom: s.alt_geom[i] ?? null,
        gs: s.gs[i] ?? null,
        ias: s.ias[i] ?? null,
        airborne: s.airborne[i] ?? false,
      });
    }
  });
  return out;
}

/** Spans (start, end ms) of consecutive on-ground points. */
function groundSpans(w: WindowReport): [number, number][] {
  const s = w.series;
  const out: [number, number][] = [];
  let start: number | null = null;
  for (let i = 0; i <= s.t.length; i++) {
    const ground = i < s.t.length && !s.airborne[i];
    if (ground && start === null) start = i;
    if (!ground && start !== null) {
      out.push([s.t[start]!, s.t[Math.min(i, s.t.length - 1)]!]);
      start = null;
    }
  }
  return out;
}

function xAxis(w: WindowReport, show: boolean) {
  const text = new Map(w.ticks.map((t) => [t.ms, tickText(t)]));
  return {
    type: "time" as const,
    domain: [new Date(w.start.ms), new Date(w.end.ms)],
    ticks: w.ticks.map((t) => new Date(t.ms)),
    tickFormat: (d: Date) => (show ? (text.get(d.getTime()) ?? "") : ""),
    grid: true,
    label: null,
    tickSize: show ? 4 : 0,
  };
}

function legMarks(w: WindowReport, top: number) {
  const legs = w.legs.map((l) => ({ t: new Date(l.start_ms), label: l.label }));
  return [
    Plot.ruleX(legs, { x: "t", stroke: INK_2, strokeWidth: 1, strokeDasharray: "2 2" }),
    Plot.text(legs, {
      x: "t",
      y: top,
      text: "label",
      dx: 3,
      dy: 2,
      textAnchor: "start",
      lineAnchor: "top",
      fontWeight: 700,
      fontSize: 10,
      fill: INK,
    }),
  ];
}

function gapMarks(w: WindowReport, y1: number, y2: number) {
  const gaps = w.gaps.map((g) => ({ a: new Date(g.from_ms), b: new Date(g.to_ms), m: g.minutes }));
  return [
    Plot.rect(gaps, { x1: "a", x2: "b", y1, y2, fill: GAP_FILL }),
    Plot.text(gaps, {
      x: (d: { a: Date; b: Date }) => new Date((d.a.getTime() + d.b.getTime()) / 2),
      y: y2,
      text: (d: { m: number }) => `no data ${Math.round(d.m)} min`,
      lineAnchor: "top",
      dy: 2,
      fontSize: 9,
      fill: INK_2,
    }),
  ];
}

function extent(values: (number | null)[], pad: number): [number, number] {
  let lo = Infinity;
  let hi = -Infinity;
  for (const v of values) {
    if (v === null) continue;
    if (v < lo) lo = v;
    if (v > hi) hi = v;
  }
  if (!Number.isFinite(lo)) return [0, 1];
  const p = Math.max(pad, (hi - lo) * 0.08);
  return [Math.min(0, lo), hi + p];
}

function altitudeChart(w: WindowReport, data: Row[], width: number, height: number) {
  const colour = timeColour(w.start.ms, w.end.ms);
  const [lo, hi] = extent([...w.series.alt_baro, ...w.series.alt_geom], 500);
  const band = (hi - lo) * 0.04;
  // Baro altitude as short time-coloured links between consecutive points.
  const links: { a: Row; b: Row }[] = [];
  for (let i = 1; i < data.length; i++) {
    const a = data[i - 1]!;
    const b = data[i]!;
    if (a.run === b.run && a.baro !== null && b.baro !== null) links.push({ a, b });
  }
  const ground = groundSpans(w).map(([a, b]) => ({ a: new Date(a), b: new Date(b) }));
  return Plot.plot({
    width,
    height,
    marginLeft: 52,
    marginRight: 12,
    marginTop: 8,
    marginBottom: 6,
    style: { fontSize: "10px", color: INK_2, background: "transparent" },
    x: xAxis(w, false),
    y: {
      domain: [lo, hi],
      grid: true,
      label: null,
      tickFormat: (v: number) => `${(v / 1000).toLocaleString("en-US")}k`,
      ticks: 4,
    },
    marks: [
      ...gapMarks(w, lo, hi),
      Plot.rect(ground, { x1: "a", x2: "b", y1: lo, y2: lo + band, fill: GROUND }),
      Plot.line(data, {
        x: "t",
        y: "geom",
        z: "run",
        stroke: INK_2,
        strokeWidth: 1.25,
        strokeDasharray: "1.5 2.5",
      }),
      Plot.link(links, {
        x1: (d: { a: Row }) => d.a.t,
        y1: (d: { a: Row }) => d.a.baro,
        x2: (d: { b: Row }) => d.b.t,
        y2: (d: { b: Row }) => d.b.baro,
        stroke: (d: { a: Row }) => colour(d.a.t.getTime()),
        strokeWidth: 2,
        strokeLinecap: "round",
      }),
      ...legMarks(w, hi),
      Plot.tip(
        data.filter((d) => d.baro !== null),
        Plot.pointerX({
          x: "t",
          y: "baro",
          title: (d: Row) =>
            `${d.t.toISOString().slice(11, 19)}Z\n${d.baro} ft baro${d.geom !== null ? `\n${d.geom} ft geom` : ""}`,
        }),
      ),
    ],
  });
}

function speedChart(w: WindowReport, data: Row[], width: number, height: number) {
  const [, hi] = extent([...w.series.gs, ...w.series.ias], 20);
  return Plot.plot({
    width,
    height,
    marginLeft: 52,
    marginRight: 12,
    marginTop: 8,
    marginBottom: 30,
    style: { fontSize: "10px", color: INK_2, background: "transparent" },
    x: xAxis(w, true),
    y: { domain: [0, hi], grid: true, label: null, ticks: 3 },
    marks: [
      ...gapMarks(w, 0, hi),
      Plot.line(data, {
        x: "t",
        y: "ias",
        z: "run",
        stroke: INK_2,
        strokeWidth: 1.25,
        strokeDasharray: "1.5 2.5",
      }),
      Plot.line(data, { x: "t", y: "gs", z: "run", stroke: INK, strokeWidth: 1.5 }),
      ...legMarks(w, hi),
      Plot.tip(
        data.filter((d) => d.gs !== null),
        Plot.pointerX({
          x: "t",
          y: "gs",
          title: (d: Row) =>
            `${d.t.toISOString().slice(11, 19)}Z\n${d.gs} kt GS${d.ias !== null ? `\n${d.ias} kt IAS` : ""}`,
        }),
      ),
    ],
  });
}

/** Width of the profile in CSS px: the page's content width (7.4 in at 96 px/in). */
export const PROFILE_WIDTH = 710;
/** Chart heights in CSS px. The chart boxes take them before the charts are
 * drawn, so the page's layout (and the map's fit, which measures the map
 * when it is created) is final from the first render. */
const ALT_HEIGHT = 128;
const SPEED_HEIGHT = 112;

export default function Profile({ w }: { w: WindowReport }) {
  const alt = useRef<HTMLDivElement>(null);
  const spd = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const done = waitFor(`profile-${w.number}`);
    const data = rows(w);
    const a = altitudeChart(w, data, PROFILE_WIDTH, ALT_HEIGHT);
    const b = speedChart(w, data, PROFILE_WIDTH, SPEED_HEIGHT);
    alt.current?.replaceChildren(a);
    spd.current?.replaceChildren(b);
    done();
    return () => {
      a.remove();
      b.remove();
    };
  }, [w]);

  const hasGeom = w.series.alt_geom.some((v) => v !== null);
  const hasIas = w.series.ias.some((v) => v !== null);
  return (
    <section className="profile" aria-label="Altitude and speed profile">
      <div className="panel-title">
        <span className="panel-name">Altitude, ft</span>
        <span className="key">
          <span className="swatch swatch-time" /> barometric (colour = time, as on the map)
        </span>
        {hasGeom && (
          <span className="key">
            <span className="swatch swatch-dotted" /> geometric
          </span>
        )}
        <span className="key">
          <span className="swatch swatch-ground" /> on the ground
        </span>
      </div>
      <div className="chart" ref={alt} style={{ height: ALT_HEIGHT }} />
      <div className="panel-title">
        <span className="panel-name">Speed, kt</span>
        <span className="key">
          <span className="swatch swatch-solid" /> ground speed
        </span>
        {hasIas && (
          <span className="key">
            <span className="swatch swatch-dotted" /> indicated airspeed
          </span>
        )}
      </div>
      <div className="chart" ref={spd} style={{ height: SPEED_HEIGHT }} />
      <div className="axis-note">
        {w.tick_zone === "UTC"
          ? "Time, UTC"
          : `Local time, ${w.start.abbreviation} (${w.tick_zone})`}
      </div>
    </section>
  );
}
