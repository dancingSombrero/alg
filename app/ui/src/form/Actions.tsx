// The Page and Archive icons: each opens a small menu (PDF or HTML; the zip).
// Greyed out until there is a result with data. Used per row and, combined,
// at the top of the windows.

import { useEffect, useId, useRef, useState } from "react";
import type { ReportFormat } from "../tauri";

export type Save = { kind: "report"; format: ReportFormat } | { kind: "archive" };

interface Item {
  label: string;
  save: Save;
}

function Menu({
  icon,
  label,
  items,
  disabled,
  onSave,
}: {
  icon: string;
  label: string;
  items: Item[];
  disabled: boolean;
  onSave: (s: Save) => void;
}) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);
  return (
    <div className="menu" ref={ref}>
      <button
        type="button"
        className="icon-button"
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={id}
        disabled={disabled}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => e.key === "Escape" && setOpen(false)}
      >
        {icon}
      </button>
      {open && (
        <ul className="menu-list" role="menu" id={id} aria-label={label}>
          {items.map((it) => (
            <li key={it.label} role="none">
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setOpen(false);
                  onSave(it.save);
                }}
              >
                {it.label}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export default function Actions({
  what,
  disabled,
  onSave,
}: {
  /** "window 2" or "combined", for the labels. */
  what: string;
  disabled: boolean;
  onSave: (s: Save) => void;
}) {
  return (
    <div className="actions">
      <Menu
        icon="📄"
        label={`Page, ${what}`}
        disabled={disabled}
        onSave={onSave}
        items={[
          { label: "Save PDF…", save: { kind: "report", format: "pdf" } },
          { label: "Save HTML…", save: { kind: "report", format: "html" } },
        ]}
      />
      <Menu
        icon="🗜"
        label={`Archive, ${what}`}
        disabled={disabled}
        onSave={onSave}
        items={[{ label: "Save archive (.zip)…", save: { kind: "archive" } }]}
      />
    </div>
  );
}
