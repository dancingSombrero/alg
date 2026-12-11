// One time-window row: delete, start date-time and zone → end date-time and
// zone, then the row's status. The window is checked in Rust as it changes.

import { useEffect, type ReactNode } from "react";
import type { Backend } from "../backend";
import type { Fold, WindowCheck, WindowInput } from "../tauri";
import ZonePicker from "./ZonePicker";
import { endZone } from "./state";
import { hoursText, utcText } from "./format";

const CHECK_DELAY_MS = 250;

function Check({
  check,
  input,
  onFold,
}: {
  check: WindowCheck | null;
  input: WindowInput;
  onFold: (which: "start" | "end", fold: Fold) => void;
}) {
  if (!input.start || !input.end || !check) return null;
  const e = check.error;
  if (e) {
    if (e.kind === "ambiguous" && e.which) {
      const which = e.which;
      return (
        <div className="row-check ambiguous" role="group" aria-label={`Which ${which} time?`}>
          <span>The {which} time occurs twice (daylight saving time ends). Which one?</span>
          {e.choices.map((c) => (
            <button key={c.fold} type="button" onClick={() => onFold(which, c.fold)}>
              {c.fold === "earlier" ? "Earlier" : "Later"} ({c.abbreviation}, UTC{c.offset})
            </button>
          ))}
        </div>
      );
    }
    return (
      <div className="row-check invalid" role="alert">
        {e.text}
      </div>
    );
  }
  return (
    <div className="row-check valid">
      UTC {utcText(check.start_utc ?? "")} – {utcText(check.end_utc ?? "")} ·{" "}
      {hoursText(check.hours ?? 0)}
      {(input.start_fold || input.end_fold) && (
        <> · {[check.start_label, check.end_label].join(" – ")}</>
      )}
      {check.warnings.map((w) => (
        <span key={w.kind} className="row-warning">
          {" "}
          · {w.text}
        </span>
      ))}
    </div>
  );
}

export default function WindowRow({
  backend,
  n,
  input,
  check,
  zones,
  disabled,
  status,
  onEdit,
  onCheck,
  onRemove,
}: {
  backend: Backend;
  /** 1-based row number, for labels. */
  n: number;
  input: WindowInput;
  check: WindowCheck | null;
  zones: string[];
  disabled: boolean;
  /** The progress bar and actions (p4/progress). */
  status?: ReactNode;
  onEdit: (patch: Partial<WindowInput>) => void;
  onCheck: (c: WindowCheck) => void;
  onRemove: () => void;
}) {
  useEffect(() => {
    if (!input.start || !input.end) return;
    let live = true;
    const t = setTimeout(() => {
      backend
        .checkWindow(input)
        .then((c) => live && onCheck(c))
        .catch(() => undefined);
    }, CHECK_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(t);
    };
    // onCheck is a dispatch wrapper.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [backend, input]);

  return (
    <li className="window-row" aria-label={`Window ${n}`}>
      <div className="row-line">
        <button
          type="button"
          className="icon-button"
          aria-label={`Delete window ${n}`}
          title="Delete this window"
          disabled={disabled}
          onClick={onRemove}
        >
          🗑
        </button>
        <input
          type="datetime-local"
          step={60}
          aria-label={`Window ${n} start`}
          value={input.start}
          disabled={disabled}
          onChange={(e) => onEdit({ start: e.target.value })}
        />
        <ZonePicker
          label={`Window ${n} start zone`}
          value={input.start_zone}
          zones={zones}
          disabled={disabled}
          onChange={(z) => onEdit({ start_zone: z })}
        />
        <span className="arrow" aria-hidden="true">
          →
        </span>
        <input
          type="datetime-local"
          step={60}
          aria-label={`Window ${n} end`}
          value={input.end}
          disabled={disabled}
          onChange={(e) => onEdit({ end: e.target.value })}
        />
        <ZonePicker
          label={`Window ${n} end zone`}
          value={endZone(input)}
          zones={zones}
          disabled={disabled}
          onChange={(z) => onEdit({ end_zone: z === input.start_zone ? "" : z })}
        />
        {status}
      </div>
      <Check
        check={check}
        input={input}
        onFold={(which, fold) =>
          onEdit(which === "start" ? { start_fold: fold } : { end_fold: fold })
        }
      />
    </li>
  );
}
