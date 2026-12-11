import { afterEach, describe, expect, it } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { checkWindow, generate, resolveAircraft, type JobEvent } from "./tauri";

afterEach(() => clearMocks());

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
});
