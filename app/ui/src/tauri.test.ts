import { afterEach, describe, expect, it, vi } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { checkWindow, generate, resolveAircraft, saveReport, type JobEvent } from "./tauri";

afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
});

describe("command wrappers", () => {
  it("pass arguments by the names the commands take", async () => {
    const calls: [string, unknown][] = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === "resolve_aircraft") return { ok: true, hex: "a4417d", summary: "a4417d" };
      if (cmd === "check_window") return { valid: true };
      return null;
    });
    expect((await resolveAircraft("N3731T")).hex).toBe("a4417d");
    const w = {
      start: "2026-12-08T11:00",
      start_zone: "America/New_York",
      start_fold: null,
      end: "2026-12-08T15:00",
      end_zone: "",
      end_fold: null,
    };
    await checkWindow(w);
    expect(calls).toEqual([
      ["resolve_aircraft", { input: "N3731T" }],
      ["check_window", { input: w }],
    ]);
  });

  it("streams generation events through a channel", async () => {
    mockIPC((cmd, args) => {
      if (cmd !== "generate") return null;
      const a = args as { onEvent: { id: number } };
      // A channel is a registered callback; Rust sends `{ message, index }`.
      const internals = (
        window as unknown as {
          __TAURI_INTERNALS__: { runCallback: (id: number, data: unknown) => void };
        }
      ).__TAURI_INTERNALS__;
      const send = (m: unknown, index: number) =>
        internals.runCallback(a.onEvent.id, { message: m, index });
      send({ event: "progress", id: 1, stage: "fetching", text: "fetching", fraction: 0.5 }, 0);
      send({ event: "finished", id: 1, status: "green", summary: "ok", warnings: [] }, 1);
      return [{ id: 1, status: "green" }];
    });
    const events: JobEvent[] = [];
    const out = await generate("N3731T", [], (e) => events.push(e));
    expect(out).toEqual([{ id: 1, status: "green" }]);
    expect(events.map((e) => e.event)).toEqual(["progress", "finished"]);
  });

  it("saves HTML and PDF from the standalone template with the model injected", async () => {
    const template =
      '<html><head><title>x</title></head><body><script type="application/json" id="alg-report"></script></body></html>';
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response(template, { status: 200 })),
    );
    const calls: [string, Record<string, unknown>][] = [];
    mockIPC((cmd, args) => {
      calls.push([cmd, args as Record<string, unknown>]);
      if (cmd === "report_model")
        return { model: { aircraft: { title: "N3731T <a4417d>" } }, stem: "N3731T_x_combined" };
      if (cmd === "save_html") return { path: "C:\\out\\N3731T_x_combined.html", warning: null };
      if (cmd === "save_pdf")
        return { path: "C:\\out\\a.pdf", warning: "some map tiles did not load" };
      return null;
    });
    expect(await saveReport([2, 1], true, "html")).toBe("C:\\out\\N3731T_x_combined.html");
    expect(calls[0]).toEqual(["report_model", { ids: [2, 1], combined: true }]);
    const [cmd, args] = calls[1]!;
    expect(cmd).toBe("save_html");
    expect(args.stem).toBe("N3731T_x_combined");
    const html = args.contents as string;
    expect(html).toContain(
      'id="alg-report" data-tiles="osm">{"aircraft":{"title":"N3731T \\u003ca4417d>"}}',
    );
    expect(html).toContain("<title>N3731T &lt;a4417d> · track log</title>");

    expect(await saveReport([1], false, "pdf")).toBe(
      "C:\\out\\a.pdf (some map tiles did not load)",
    );
    expect(calls[2]).toEqual(["report_model", { ids: [1], combined: false }]);
    expect(calls[3]![0]).toBe("save_pdf");
    expect(calls[3]![1].contents).toBe(html);
  });
});
