// A searchable IANA zone picker: type any part of the name ("new y" finds
// America/New_York), arrows to move, Enter to pick, Escape to cancel.

import { useId, useMemo, useState } from "react";
import { matchZones } from "./format";

export default function ZonePicker({
  label,
  value,
  zones,
  disabled = false,
  onChange,
}: {
  label: string;
  disabled?: boolean;
  value: string;
  zones: string[];
  onChange: (zone: string) => void;
}) {
  const id = useId();
  const [query, setQuery] = useState<string | null>(null);
  const [active, setActive] = useState(0);
  const open = query !== null;
  const shown = useMemo(() => (open ? matchZones(zones, query) : []), [open, zones, query]);

  const pick = (z: string | undefined) => {
    if (z) onChange(z);
    setQuery(null);
  };

  return (
    <div className="zone-picker">
      <input
        type="text"
        role="combobox"
        aria-label={label}
        aria-expanded={open}
        aria-controls={`${id}-list`}
        aria-activedescendant={open && shown[active] ? `${id}-${active}` : undefined}
        autoComplete="off"
        spellCheck={false}
        disabled={disabled}
        value={open ? query : value}
        onFocus={(e) => {
          setQuery("");
          setActive(0);
          e.currentTarget.select();
        }}
        onChange={(e) => {
          setQuery(e.target.value);
          setActive(0);
        }}
        onKeyDown={(e) => {
          if (!open) return;
          if (e.key === "ArrowDown") {
            e.preventDefault();
            setActive((i) => Math.min(i + 1, shown.length - 1));
          } else if (e.key === "ArrowUp") {
            e.preventDefault();
            setActive((i) => Math.max(i - 1, 0));
          } else if (e.key === "Enter") {
            e.preventDefault();
            pick(shown[active]);
          } else if (e.key === "Escape") {
            setQuery(null);
          }
        }}
        onBlur={() => {
          // An exact name typed in full counts; anything else keeps the old zone.
          const exact = query && zones.find((z) => z.toLowerCase() === query.trim().toLowerCase());
          pick(exact || undefined);
        }}
      />
      {open && (
        <ul className="zone-list" role="listbox" id={`${id}-list`} aria-label={`${label} zones`}>
          {shown.length === 0 && <li className="zone-none">No matching zone</li>}
          {shown.map((z, i) => (
            <li
              key={z}
              id={`${id}-${i}`}
              role="option"
              aria-selected={i === active}
              className={i === active ? "active" : undefined}
              // mousedown, so the pick happens before the input's blur.
              onMouseDown={(e) => {
                e.preventDefault();
                pick(z);
              }}
            >
              {z}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
