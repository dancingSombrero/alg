import { render, screen, within } from "@testing-library/react";
import single_ from "../../../../fixtures/golden/report/single.json";
import combined from "../../../../fixtures/golden/report/combined.json";
import ReportDocument from "./ReportDocument";
import { parseReport, type Series } from "./model";
import { breaks, positionAt, runs, tickText, BREAK_MS } from "./segments";
import { rampAt, timeColour } from "./timeColour";
import { duration, feet } from "./format";
import { latLon, pagePlan, SUMMARY_ROWS_PER_PAGE } from "./pages";
import { niceStep, sharedTicks } from "./scales";

describe("report page", () => {
  it("renders the header, summary, legs and sources of a single report", async () => {
    const report = parseReport(single_);
    render(<ReportDocument report={report} tiles="none" />);
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
      "N3731T · B738 BOEING 737-800",
    );
    expect(screen.getByText(/2026-12-08 07:18 EST – 07:21 EST/)).toBeInTheDocument();
    expect(screen.getByText(/2026-12-08 12:18 – 12:21 UTC/)).toBeInTheDocument();
    expect(
      screen.getByText(/^ADS-B track log · generated 2026-12-10 14:30 EST$/),
    ).toBeInTheDocument();
    // The hex on its own line, with the owner; no "DB flags: none".
    expect(document.querySelector(".ident")).toHaveTextContent(/^HEX ID: a4417d$/);
    expect(document.body.textContent).not.toMatch(/DB flags/);
    expect(document.querySelector(".period")).toHaveTextContent(/^Timeframe: 2026-12-08/);
    expect(document.querySelector(".tool")).toHaveTextContent(/^alg \S+$/);
    expect(screen.getByText("1 warning")).toBeInTheDocument();
    expect(screen.getByText("timeframe may exclude the end of a flight")).toBeInTheDocument();
    const legs = screen.getByRole("table");
    expect(within(legs).getByText("L1")).toBeInTheDocument();
    expect(within(legs).getByText("2,625 ft")).toBeInTheDocument();
    const sha = report.windows[0]!.sources[0]!.trace!.sha256;
    expect(screen.getByText(sha)).toBeInTheDocument();
    // One line per day: the release names the archive; no per-part URLs.
    expect(document.querySelector(".sources")!.textContent).not.toMatch(/\.tar\.a[a-z]/);
    expect(screen.getByRole("link", { name: "v2026.12.08-planes-readsb-prod-0" })).toHaveAttribute(
      "href",
      "https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-prod-0",
    );
    expect(
      screen.getByText(/Contains data from adsb.lol, made available under ODbL 1.0./),
    ).toBeInTheDocument();
    expect(screen.getByText("Relevant dataset can be furnished upon request.")).toBeInTheDocument();
    // The profile: one chart, altitude on the left axis and speed on the right.
    expect(document.querySelectorAll(".profile .chart")).toHaveLength(1);
    expect(screen.getByText("Altitude, ft")).toBeInTheDocument();
    expect(screen.getByText("Speed, kt")).toBeInTheDocument();
    // Polish: full-thousands altitude labels, a green ground-speed line, no
    // "(colour = time …)" note, and only warnings, points and legs above the map.
    const chart = document.querySelector(".profile .chart")!;
    const labels = [...chart.querySelectorAll("text")].map((t) => t.textContent);
    expect(labels).toEqual(expect.arrayContaining(["1,000", "2,000"]));
    expect(labels.some((l) => /\dk$/.test(l ?? ""))).toBe(false);
    expect(chart.querySelector('[stroke="#1e7b45"]')).not.toBeNull();
    expect(document.querySelector(".profile")).not.toHaveTextContent(/colour = time/);
    expect(document.querySelector(".facts")).not.toHaveTextContent(/airborne|max/);
    // The time key runs from the first point to the last, not the window.
    const w = parseReport(single_).windows[0]!;
    expect(w.plot.start_ms).toBe(w.series.t[0]);
    expect(w.plot.start_ms).toBeGreaterThan(w.start.ms);
    const keyTicks = [...document.querySelectorAll(".time-key-tick")] as HTMLElement[];
    const span = w.plot.end_ms - w.plot.start_ms;
    expect(parseFloat(keyTicks[0]!.style.left)).toBeCloseTo(
      ((w.ticks[0]!.ms - w.plot.start_ms) / span) * 100,
    );
    // One page: no page number.
    expect(document.querySelector(".page-no")).toBeNull();
    expect(document.querySelector(".page.numbered")).toBeNull();
  });

  it("shows DB markers and the owner beside the hex only when known", () => {
    const r = parseReport(single_);
    render(
      <ReportDocument
        report={{
          ...r,
          aircraft: {
            ...r.aircraft,
            owner: "DELTA AIR LINES INC",
            db_flags_text: ["military", "LADD"],
          },
        }}
        tiles="none"
      />,
    );
    expect(document.querySelector(".ident")).toHaveTextContent(
      /^HEX ID: a4417d · Military · LADD · Owner: DELTA AIR LINES INC$/,
    );
  });

  it("renders a summary page, then one page per window, and reports ready", async () => {
    render(<ReportDocument report={parseReport(combined)} tiles="none" />);
    const pages = document.querySelectorAll("article.page");
    expect(pages).toHaveLength(3);
    expect(pages[0]).toHaveClass("summary-page");
    expect(
      screen.getByText(/^Combined ADS-B track log · 2 flights · generated /),
    ).toBeInTheDocument();
    expect(
      within(pages[0] as HTMLElement).getByRole("columnheader", { name: "Timeframe" }),
    ).toBeInTheDocument();
    expect(pages[0]!.querySelector(".period")).toBeNull();
    const summary = within(pages[0] as HTMLElement);
    const body = summary.getAllByRole("row").slice(1);
    expect(body).toHaveLength(2);
    // Window 1 is on page 2, window 2 on page 3.
    expect(within(body[0]!).getAllByRole("cell").at(-1)).toHaveTextContent("2");
    expect(within(body[1]!).getAllByRole("cell").at(-1)).toHaveTextContent("3");
    expect(within(body[0]!).getByText("25.8007° N, 80.3011° W")).toBeInTheDocument();
    // Each flight page names itself in its header, not in its footer.
    expect(screen.getAllByText(/^ADS-B track log · flight \d of 2 · generated /)).toHaveLength(2);
    expect([...document.querySelectorAll(".tool")].map((t) => t.textContent)).not.toContain(
      expect.stringMatching(/flight/),
    );
    // The page number follows each page, centred in its bottom margin.
    const numbers = [...pages].map((p) => p.nextElementSibling);
    expect(numbers.map((n) => n?.className)).toEqual(["page-no", "page-no", "page-no"]);
    expect(numbers.map((n) => n?.textContent)).toEqual([
      "Page 1 of 3",
      "Page 2 of 3",
      "Page 3 of 3",
    ]);
    expect([...pages].every((p) => p.classList.contains("numbered"))).toBe(true);
    expect(document.body.dataset.ready).toBe("1");
  });

  it("rejects a model of another format", () => {
    expect(() => parseReport({ format: "alg-archive/1" })).toThrow(/not a report model/);
    expect(() => parseReport({ format: "alg-report/1", windows: [] })).toThrow(/no windows/);
  });
});

function series(t: number[], leg: number[]): Series {
  return {
    t,
    leg,
    lat: t.map((_, i) => i),
    lon: t.map((_, i) => -i),
    alt_baro: t.map(() => 1000),
    alt_geom: t.map(() => null),
    gs: t.map(() => 100),
    ias: t.map(() => null),
    airborne: t.map(() => true),
  };
}

describe("segments", () => {
  const s = series([0, 1000, 2000, 2000 + BREAK_MS + 1, 3e6, 3e6 + 1000], [1, 1, 1, 1, 2, 2]);
  it("splits runs at gaps and leg changes", () => {
    expect(runs(s)).toEqual([
      [0, 2],
      [3, 3],
      [4, 5],
    ]);
    expect(breaks(s)).toEqual([[2, 3]]);
  });
  it("interpolates positions inside runs only", () => {
    expect(positionAt(s, 500)).toEqual([0.5, -0.5]);
    expect(positionAt(s, 1000)).toEqual([1, -1]);
    expect(positionAt(s, 100_000)).toBeNull();
    expect(positionAt(s, -1)).toBeNull();
  });
  it("labels ticks with the date where it shows", () => {
    expect(tickText({ ms: 0, label: "00:00", date: "2026-12-02" })).toBe("00:00\n2026-12-02");
    expect(tickText({ ms: 0, label: "02:00", date: null })).toBe("02:00");
  });
});

describe("time colour", () => {
  it("runs light to dark over the window and clamps", () => {
    expect(rampAt(0)).toBe("#6aabf1");
    expect(rampAt(1)).toBe("#0e3d7e");
    expect(rampAt(-3)).toBe("#6aabf1");
    expect(rampAt(Number.NaN)).toBe("#6aabf1");
    const c = timeColour(1000, 2000);
    expect(c(2000)).toBe("#0e3d7e");
  });
});

describe("format", () => {
  it("formats feet and durations", () => {
    expect(feet(37025)).toBe("37,025 ft");
    expect(feet(null)).toBe("–");
    expect(duration(177)).toBe("2 h 57 min");
    expect(duration(1.7)).toBe("2 min");
  });
});

describe("embedded map tiles", () => {
  it("draws tiles from the page's alg-tiles block, never from the server", () => {
    const block = document.createElement("script");
    block.type = "application/json";
    block.id = "alg-tiles";
    block.textContent = "{}";
    document.body.append(block);
    try {
      render(<ReportDocument report={parseReport(single_)} tiles="osm" />);
      const imgs = [...document.querySelectorAll<HTMLImageElement>("img.leaflet-tile")];
      expect(imgs.length).toBeGreaterThan(0);
      expect(imgs.every((i) => i.src.startsWith("data:"))).toBe(true);
    } finally {
      block.remove();
    }
  });
});

describe("profile scales", () => {
  it("puts the speed ticks on the altitude gridlines", () => {
    // 3,500 ft and 119 kt (a light aircraft): 1k ft steps and 50 kt steps.
    const t = sharedTicks(3500, 119);
    expect(t.ticks).toEqual([0, 1000, 2000, 3000]);
    expect(t.speedStep).toBe(50);
    expect(t.toAlt(100)).toBe(2000);
    // An airliner: 44,000 ft and 540 kt: 10k ft and 150 kt steps.
    const a = sharedTicks(44000, 540);
    expect(a.ticks).toEqual([0, 10000, 20000, 30000, 40000]);
    expect(a.speedStep).toBe(150);
    expect(niceStep(34)).toBe(50);
    expect(niceStep(0.3)).toBe(0.5);
  });
});

describe("pages", () => {
  it("numbers summary pages before the window pages", () => {
    const r = parseReport(combined);
    const many = {
      ...r,
      windows: Array.from({ length: SUMMARY_ROWS_PER_PAGE + 1 }, (_, i) => ({
        ...r.windows[0]!,
        number: i + 1,
      })),
    };
    const plan = pagePlan(many);
    expect(plan.summaryPages.map((p) => p.length)).toEqual([SUMMARY_ROWS_PER_PAGE, 1]);
    expect(plan.windowPage(1)).toBe(3);
    expect(plan.total).toBe(SUMMARY_ROWS_PER_PAGE + 3);
    const single = pagePlan(parseReport(single_));
    expect(single.summaryPages).toEqual([]);
    expect(single.windowPage(1)).toBe(1);
  });
  it("formats positions with hemispheres", () => {
    expect(latLon({ lat: -33.94612, lon: 151.17702 })).toBe("33.9461° S, 151.1770° E");
  });
});
