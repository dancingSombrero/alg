import { act, render, screen, waitFor, within, fireEvent } from "@testing-library/react";
import App from "./App";
import { AMBIGUOUS, fakeBackend, result, validCheck } from "./test-backend";
import { matchZones } from "./form/format";
import { canGenerate, initialState, reduce, rowsToSend } from "./form/state";
import { tauriBackend } from "./backend";
import type { JobEvent, WindowResult } from "./tauri";

function type(el: HTMLElement, value: string) {
  fireEvent.change(el, { target: { value } });
}

async function fillRow(n: number, start: string, end: string) {
  type(screen.getByLabelText(`Window ${n} start`), start);
  type(screen.getByLabelText(`Window ${n} end`), end);
}

describe("App", () => {
  it("renders the header and ODbL attribution", () => {
    render(<App backend={fakeBackend()} />);
    expect(screen.getByRole("heading", { name: "ALG" })).toBeInTheDocument();
    expect(screen.getByText(/ODbL 1\.0/)).toBeInTheDocument();
  });

  it("shows the core as not connected outside Tauri", async () => {
    render(<App backend={tauriBackend} />);
    expect(await screen.findByText(/not connected/)).toBeInTheDocument();
  });

  it("resolves the aircraft as it is typed and shows the database state", async () => {
    const b = fakeBackend();
    render(<App backend={b} />);
    expect(await screen.findByText("Aircraft database: 600000 aircraft")).toBeInTheDocument();
    type(screen.getByLabelText(/Tail Number/), "N3731T");
    expect(await screen.findByText("(a4417d · B738 · BOEING 737-800)")).toBeInTheDocument();
    type(screen.getByLabelText(/Tail Number/), "XX-NOPE");
    expect(await screen.findByText("XX-NOPE: not found")).toBeInTheDocument();
    expect(b.resolveAircraft).toHaveBeenLastCalledWith("XX-NOPE");
  });

  it("starts the first row on the system zone and checks windows in Rust", async () => {
    const b = fakeBackend();
    render(<App backend={b} />);
    await waitFor(() =>
      expect(screen.getByLabelText("Window 1 start zone")).toHaveValue("America/New_York"),
    );
    // The end zone follows the start zone.
    expect(screen.getByLabelText("Window 1 end zone")).toHaveValue("America/New_York");
    await fillRow(1, "2026-12-08T11:00", "2026-12-08T15:00");
    expect(await screen.findByText(/UTC 2026-12-08 16:00 – 2026-12-08 20:00 · 4 h/)).toBeVisible();
    expect(b.checkWindow).toHaveBeenLastCalledWith({
      start: "2026-12-08T11:00",
      start_zone: "America/New_York",
      start_fold: null,
      end: "2026-12-08T15:00",
      end_zone: "",
      end_fold: null,
    });
  });

  it("asks which instance of a repeated local time is meant", async () => {
    const b = fakeBackend({
      check: (w) => (w.start_fold ? validCheck() : AMBIGUOUS),
    });
    render(<App backend={b} />);
    await fillRow(1, "2026-11-01T01:30", "2026-11-01T05:00");
    const choice = await screen.findByRole("group", { name: "Which start time?" });
    fireEvent.click(within(choice).getByRole("button", { name: /Later \(EST, UTC-05\)/ }));
    await waitFor(() =>
      expect(b.checkWindow).toHaveBeenLastCalledWith(
        expect.objectContaining({ start_fold: "later" }),
      ),
    );
    expect(await screen.findByText(/UTC 2026-12-08 16:00/)).toBeVisible();
  });

  it("enables Generate once the aircraft and a window are valid, and runs only new rows", async () => {
    const b = fakeBackend();
    render(<App backend={b} />);
    const gen = screen.getByRole("button", { name: "Generate" });
    expect(gen).toBeDisabled();
    type(screen.getByLabelText(/Tail Number/), "N3731T");
    await screen.findByText(/a4417d · B738/);
    expect(gen).toBeDisabled();
    await fillRow(1, "2026-12-08T11:00", "2026-12-08T15:00");
    await waitFor(() => expect(gen).toBeEnabled());
    fireEvent.click(gen);
    expect(await screen.findByText("No warnings")).toBeInTheDocument();
    expect(b.generate).toHaveBeenCalledTimes(1);
    expect(b.generate.mock.calls[0]![1].map((r) => r.id)).toEqual([1]);
    // Nothing new to do.
    expect(gen).toBeDisabled();

    fireEvent.click(screen.getByRole("button", { name: "+ Add window" }));
    expect(screen.getByLabelText("Window 2 start zone")).toHaveValue("America/New_York");
    await fillRow(2, "2026-12-08T08:00", "2026-12-08T10:00");
    await waitFor(() => expect(gen).toBeEnabled());
    fireEvent.click(gen);
    await waitFor(() => expect(b.generate).toHaveBeenCalledTimes(2));
    // Every valid row is sent; the core skips the finished one.
    expect(b.generate.mock.calls[1]![1].map((r) => r.id)).toEqual([1, 2]);
  });

  it("forgets a finished row's result when it is edited or deleted", async () => {
    const b = fakeBackend();
    render(<App backend={b} />);
    type(screen.getByLabelText(/Tail Number/), "N3731T");
    await screen.findByText(/a4417d · B738/);
    await fillRow(1, "2026-12-08T11:00", "2026-12-08T15:00");
    const gen = screen.getByRole("button", { name: "Generate" });
    await waitFor(() => expect(gen).toBeEnabled());
    fireEvent.click(gen);
    await screen.findByText("No warnings");
    type(screen.getByLabelText("Window 1 end"), "2026-12-08T16:00");
    expect(b.forgetRow).toHaveBeenCalledWith(1);
    expect(screen.queryByText("No warnings")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Delete window 1" }));
    expect(screen.queryByLabelText("Window 1 start")).toBeNull();
  });

  it("imports CSV windows into rows, replacing the blank one", async () => {
    const w = (start: string, end: string, zone = "America/New_York") => ({
      start,
      start_zone: zone,
      start_fold: null,
      end,
      end_zone: zone,
      end_fold: null,
    });
    const b = fakeBackend({
      imported: {
        file: "timeframes.csv",
        windows: [
          w("2026-01-15T08:00", "2026-01-15T12:00"),
          w("2026-12-10T08:00", "2026-12-10T12:00"),
        ],
        errors: ["line 4: start: EST is not in effect in America/New_York at 2026-07-15T08:00"],
      },
    });
    render(<App backend={b} />);
    fireEvent.click(screen.getByRole("button", { name: "Import CSV…" }));
    expect(await screen.findByLabelText("Window 2 start")).toHaveValue("2026-12-10T08:00");
    expect(screen.getByLabelText("Window 1 start")).toHaveValue("2026-01-15T08:00");
    expect(screen.queryByLabelText("Window 3 start")).toBeNull();
    const notice = screen.getByRole("status");
    expect(notice).toHaveTextContent(/^Imported 2 windows from timeframes\.csv; 1 line skipped:/);
    expect(notice).toHaveTextContent(/line 4: start: EST is not in effect/);
    // Each imported row is checked like a typed one.
    await waitFor(() =>
      expect(b.checkWindow).toHaveBeenCalledWith(w("2026-12-10T08:00", "2026-12-10T12:00")),
    );
  });

  it("offers to retry the aircraft database and opens the log folder", async () => {
    const b = fakeBackend();
    b.aircraftDbStatus.mockResolvedValue({
      state: "unavailable",
      text: "Aircraft database: it could not be downloaded",
      records: 0,
      detail: "GET https://example.invalid: timed out",
    });
    render(<App backend={b} />);
    fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
    expect(b.retryAircraftDb).toHaveBeenCalled();
    expect(screen.getByText(/could not be downloaded/)).toHaveAttribute(
      "title",
      "GET https://example.invalid: timed out",
    );
    fireEvent.click(await screen.findByRole("button", { name: "Open log folder" }));
    expect(b.openLogFolder).toHaveBeenCalled();
  });

  it("shows a failed generation", async () => {
    const b = fakeBackend({ generate: async () => Promise.reject(new Error("offline")) });
    render(<App backend={b} />);
    type(screen.getByLabelText(/Tail Number/), "N3731T");
    await screen.findByText(/a4417d · B738/);
    await fillRow(1, "2026-12-08T11:00", "2026-12-08T15:00");
    const gen = screen.getByRole("button", { name: "Generate" });
    await waitFor(() => expect(gen).toBeEnabled());
    fireEvent.click(gen);
    expect(await screen.findByRole("alert")).toHaveTextContent("Generation failed: offline");
  });
});

describe("progress and actions", () => {
  async function generated(b: ReturnType<typeof fakeBackend>) {
    render(<App backend={b} />);
    type(screen.getByLabelText(/Tail Number/), "N3731T");
    await screen.findByText(/a4417d · B738/);
    await fillRow(1, "2026-12-08T11:00", "2026-12-08T15:00");
    const gen = screen.getByRole("button", { name: "Generate" });
    await waitFor(() => expect(gen).toBeEnabled());
    fireEvent.click(gen);
  }

  it("fills grey with the stage, then shows the status with icon, words and tooltip", async () => {
    let finish: (r: WindowResult[]) => void = () => {};
    let send: (e: JobEvent) => void = () => {};
    const b = fakeBackend({
      generate: (_rows, onEvent) => {
        send = onEvent;
        return new Promise((res) => (finish = res));
      },
    });
    await generated(b);
    const bar = await screen.findByRole("progressbar", { name: "Window 1 progress" });
    act(() =>
      send({
        event: "progress",
        id: 1,
        stage: "indexing",
        day: [1, 2],
        text: "indexing day 1/2",
        fraction: 0.3,
        bytes: 2_500_000,
      }),
    );
    expect(bar).toHaveAttribute("aria-valuenow", "30");
    expect(screen.getByText("indexing day 1/2")).toBeInTheDocument();
    expect(bar.parentElement).toHaveClass("progress-running");
    expect(bar.parentElement).toHaveAttribute("title", "indexing day 1/2 · 2.5 MB");
    // Pages and archives wait for the result.
    expect(screen.getByRole("button", { name: "Page, window 1" })).toBeDisabled();

    const amber = result(1, {
      status: "amber",
      summary: "633 points, 1 leg",
      warnings: [
        { kind: "clipped_start", text: "timeframe may exclude the start of a flight" },
        { kind: "clipped_end", text: "timeframe may exclude the end of a flight" },
      ],
    });
    act(() => send({ event: "finished", ...amber }));
    await act(async () => finish([amber]));
    expect(bar).toHaveAttribute("aria-valuenow", "100");
    expect(bar.parentElement).toHaveClass("progress-amber");
    expect(screen.getByText("2 warnings")).toBeInTheDocument();
    expect(screen.getByText("▲")).toBeInTheDocument();
    expect(bar.parentElement?.getAttribute("title")).toBe(
      "2 warnings: 633 points, 1 leg\n• timeframe may exclude the start of a flight\n• timeframe may exclude the end of a flight",
    );
  });

  it("keeps the actions greyed out for a row without data", async () => {
    const b = fakeBackend({
      generate: async (rows) =>
        rows.map((r) => result(r.id, { status: "red", summary: "no trace", has_archive: false })),
    });
    await generated(b);
    expect(await screen.findByText("No data")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Page, window 1" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Archive, combined" })).toBeDisabled();
    // Red rows can be retried.
    expect(screen.getByRole("button", { name: "Generate" })).toBeEnabled();
  });

  it("saves a row's page and archive, and the combined ones", async () => {
    const b = fakeBackend();
    await generated(b);
    await screen.findByText("No warnings");
    fireEvent.click(screen.getByRole("button", { name: "Page, window 1" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Save PDF…" }));
    await waitFor(() => expect(b.saveReport).toHaveBeenCalledWith([1], false, "pdf"));
    expect(await screen.findByRole("status")).toHaveTextContent("Saved C:\\out\\file.pdf");

    fireEvent.click(screen.getByRole("button", { name: "Archive, window 1" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Save archive (.zip)…" }));
    await waitFor(() => expect(b.saveArchive).toHaveBeenCalledWith([1], false));

    fireEvent.click(screen.getByRole("button", { name: "Page, combined" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Save HTML…" }));
    await waitFor(() => expect(b.saveReport).toHaveBeenCalledWith([1], true, "html"));

    b.saveArchive.mockRejectedValueOnce(new Error("disk full"));
    fireEvent.click(screen.getByRole("button", { name: "Archive, combined" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Save archive (.zip)…" }));
    expect(await screen.findByText("Could not save: disk full")).toBeInTheDocument();
  });
});

describe("zone picker", () => {
  const zones = ["America/New_York", "America/Chicago", "Europe/London", "Asia/Yangon", "UTC"];

  it("matches every word of the query against the name", () => {
    expect(matchZones(zones, "new y")).toEqual(["America/New_York"]);
    expect(matchZones(zones, "lond")).toEqual(["Europe/London"]);
    expect(matchZones(zones, "america")).toEqual(["America/New_York", "America/Chicago"]);
    expect(matchZones(zones, "")).toHaveLength(5);
  });

  it("picks with the keyboard", async () => {
    render(<App backend={fakeBackend()} />);
    const input = screen.getByLabelText("Window 1 start zone");
    await waitFor(() => expect(input).toHaveValue("America/New_York"));
    fireEvent.focus(input);
    type(input, "lond");
    expect(screen.getByRole("option", { name: "Europe/London" })).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter" });
    expect(input).toHaveValue("Europe/London");
    // The end zone followed.
    expect(screen.getByLabelText("Window 1 end zone")).toHaveValue("Europe/London");
  });
});

describe("form state", () => {
  it("drops results when the aircraft changes", () => {
    let s = initialState("UTC");
    s = reduce(s, { type: "info", info: { ...N3731Tinfo } });
    s = reduce(s, { type: "check", id: 1, check: validCheck() });
    expect(canGenerate(s)).toBe(true);
    expect(rowsToSend(s)).toHaveLength(1);
    s = reduce(s, { type: "start" });
    s = reduce(s, { type: "done", results: [result(1)] });
    expect(canGenerate(s)).toBe(false);
    s = reduce(s, { type: "info", info: { ...N3731Tinfo, hex: "a00001" } });
    expect(s.rows[0]!.result).toBeNull();
    expect(canGenerate(s)).toBe(true);
  });

  it("appends imported rows after filled ones", () => {
    let s = initialState("UTC");
    s = reduce(s, { type: "edit", id: 1, patch: { start: "2026-12-08T11:00" } });
    s = reduce(s, { type: "add", zone: "UTC" });
    s = reduce(s, {
      type: "import",
      inputs: [{ ...s.rows[0]!.input, start: "2026-12-09T11:00" }],
    });
    expect(s.rows.map((r) => [r.id, r.input.start])).toEqual([
      [1, "2026-12-08T11:00"],
      [3, "2026-12-09T11:00"],
    ]);
    expect(s.nextId).toBe(4);
    expect(reduce(s, { type: "import", inputs: [] })).toBe(s);
  });

  it("clears a DST choice when its time changes", () => {
    let s = initialState("America/New_York");
    s = reduce(s, { type: "edit", id: 1, patch: { start_fold: "later" } });
    expect(s.rows[0]!.input.start_fold).toBe("later");
    s = reduce(s, { type: "edit", id: 1, patch: { start: "2026-11-01T01:45" } });
    expect(s.rows[0]!.input.start_fold).toBeNull();
  });
});

const N3731Tinfo = {
  ok: true,
  hex: "a4417d",
  registration: "N3731T",
  type_code: "B738",
  description: "BOEING 737-800",
  owner: null,
  summary: "a4417d · B738 · BOEING 737-800",
  error: null,
  by: "n_number" as const,
};
