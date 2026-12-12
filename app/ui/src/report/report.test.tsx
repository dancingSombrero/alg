import { render, screen, within } from "@testing-library/react";
import single_ from "../../../../fixtures/golden/report/single.json";
import combined from "../../../../fixtures/golden/report/combined.json";
import ReportDocument from "./ReportDocument";
import { parseReport, type Series } from "./model";
import { breaks, positionAt, runs, tickText, BREAK_MS } from "./segments";
import { rampAt, timeColour } from "./timeColour";
import { duration, feet } from "./format";
import {
  latLon,
  pagePlan,
  sourceLines,
  SOURCE_LINES_ON_PAGE,
  SUMMARY_ROWS_PER_PAGE,
} from "./pages";

describe("report page", () => {
  it("renders the header, summary, legs and sources of a single report", async () => {
    const report = parseReport(single_);
    render(<ReportDocument report={report} tiles="none" />);
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
      "N3731T (a4417d) · B738 BOEING 737-800",
    );
    expect(screen.getByText(/2026-12-08 07:18 EST – 07:21 EST/)).toBeInTheDocument();
    expect(screen.getByText(/2026-12-08 12:18 – 12:21 UTC/)).toBeInTheDocument();
    expect(screen.getByText(/generated 2026-12-10 14:30 EST/)).toBeInTheDocument();
    expect(screen.getByText("1 warning")).toBeInTheDocument();
    expect(screen.getByText(/window ends while the aircraft is airborne/)).toBeInTheDocument();
    const legs = screen.getByRole("table");
    expect(within(legs).getByText("L1")).toBeInTheDocument();
    expect(within(legs).getByText("2,625 ft")).toBeInTheDocument();
    const sha = report.windows[0]!.sources[0]!.trace!.sha256;
    expect(screen.getByText(sha)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "v2026.12.08-planes-readsb-prod-0" })).toHaveAttribute(
      "href",
      "https://github.com/adsblol/globe_history_2026/releases/tag/v2026.12.08-planes-readsb-prod-0",
    );
    expect(
      screen.getByText(/Contains data from adsb.lol, made available under ODbL 1.0./),
    ).toBeInTheDocument();
    expect(screen.getByText("Relevant dataset can be furnished upon request.")).toBeInTheDocument();
    // The profile draws its two panels.
    expect(document.querySelectorAll(".profile svg").length).toBeGreaterThanOrEqual(2);
    // One page: no page number.
    expect(document.querySelector(".page-no")).toBeNull();
    expect(document.querySelector(".page.numbered")).toBeNull();
  });

  it("renders a summary page, then one page per window, and reports ready", async () => {
    render(<ReportDocument report={parseReport(combined)} tiles="none" />);
    const pages = document.querySelectorAll("article.page");
    expect(pages).toHaveLength(3);
    expect(pages[0]).toHaveClass("summary-page");
    expect(screen.getByText(/Combined ADS-B track log · 2 flights/)).toBeInTheDocument();
    const summary = within(pages[0] as HTMLElement);
    const body = summary.getAllByRole("row").slice(1);
    expect(body).toHaveLength(2);
    // Window 1 is on page 2, window 2 on page 3.
    expect(within(body[0]!).getAllByRole("cell").at(-1)).toHaveTextContent("2");
    expect(within(body[1]!).getAllByRole("cell").at(-1)).toHaveTextContent("3");
    expect(within(body[0]!).getByText("25.8007° N, 80.3011° W")).toBeInTheDocument();
    expect(screen.getAllByText(/flight \d of 2$/)).toHaveLength(2);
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
  it("gives long data-source lists a page of their own, numbered", () => {
    const r = parseReport(single_);
    const w = r.windows[0]!;
    const day = w.sources[0]!;
    const withDays = (n: number) => ({
      ...r,
      windows: [{ ...w, sources: Array.from({ length: n }, () => day) }],
    });
    // Two days of three archive parts each still fit beside the (smaller) map.
    const two = { ...day, asset_urls: ["a", "b", "c"] };
    expect(sourceLines({ ...w, sources: [two, two] })).toBeLessThanOrEqual(SOURCE_LINES_ON_PAGE);
    expect(pagePlan(withDays(1)).total).toBe(1);
    expect(pagePlan(withDays(1)).numbered).toBe(false);
    const four = pagePlan({
      ...r,
      windows: [{ ...w, sources: Array.from({ length: 4 }, () => two) }],
    });
    expect(four.total).toBe(2);
    expect(four.numbered).toBe(true);
    // In a combined report, the next window's page follows the continuation.
    const c = parseReport(combined);
    const long = { ...c.windows[0]!, sources: Array.from({ length: 4 }, () => two) };
    const plan = pagePlan({ ...c, windows: [long, c.windows[1]!] });
    expect(plan.windowPage(1)).toBe(2);
    expect(plan.windowPage(2)).toBe(4);
    expect(plan.total).toBe(4);
  });

  it("renders the continuation page with the data sources", async () => {
    const r = parseReport(single_);
    const w = r.windows[0]!;
    const two = { ...w.sources[0]!, asset_urls: ["a", "b", "c"] };
    render(
      <ReportDocument
        report={{ ...r, windows: [{ ...w, sources: [two, two, two, two] }] }}
        tiles="none"
      />,
    );
    const pages = document.querySelectorAll("article.page");
    expect(pages).toHaveLength(2);
    expect(pages[0]!.querySelector(".sources")).toBeNull();
    expect(pages[1]).toHaveClass("continued");
    expect(pages[1]!.querySelectorAll(".sources li")).toHaveLength(4);
    expect([...document.querySelectorAll(".page-no")].map((p) => p.textContent)).toEqual([
      "Page 1 of 2",
      "Page 2 of 2",
    ]);
  });

  it("formats positions with hemispheres", () => {
    expect(latLon({ lat: -33.94612, lon: 151.17702 })).toBe("33.9461° S, 151.1770° E");
  });
});
