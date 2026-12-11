// Tail number or ICAO hex, resolved as the user types (debounced), with the
// result beside the field as the first validation signal.

import { useEffect } from "react";
import type { Backend } from "../backend";
import type { AircraftInfo } from "../tauri";

export const RESOLVE_DELAY_MS = 300;

export default function AircraftField({
  backend,
  value,
  info,
  dbVersion,
  onText,
  onInfo,
}: {
  backend: Backend;
  value: string;
  info: AircraftInfo | null;
  /** Changes when the aircraft DB becomes available, to resolve again. */
  dbVersion: number;
  onText: (text: string) => void;
  onInfo: (info: AircraftInfo | null) => void;
}) {
  useEffect(() => {
    if (!value.trim()) {
      onInfo(null);
      return;
    }
    let live = true;
    const t = setTimeout(() => {
      backend
        .resolveAircraft(value)
        .then((i) => live && onInfo(i))
        .catch((e: unknown) =>
          live
            ? onInfo({
                ok: false,
                hex: null,
                registration: null,
                type_code: null,
                description: null,
                owner: null,
                summary: "",
                error: String(e instanceof Error ? e.message : e),
                by: null,
              })
            : undefined,
        );
    }, RESOLVE_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(t);
    };
    // onInfo is a dispatch wrapper; resolving again on it would loop.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [backend, value, dbVersion]);

  return (
    <>
      <label htmlFor="aircraft">Tail Number / ICAO hex:</label>
      <input
        id="aircraft"
        type="text"
        value={value}
        placeholder="N3731T or a4417d"
        autoComplete="off"
        spellCheck={false}
        aria-invalid={info !== null && !info.ok}
        aria-describedby="aircraft-info"
        onChange={(e) => onText(e.target.value)}
      />
      <span id="aircraft-info" className={info?.ok ? "resolved" : "unresolved"} aria-live="polite">
        {info?.ok ? `(${info.summary})` : (info?.error ?? "")}
      </span>
    </>
  );
}
