// Number and duration formatting shared by the report pages.

export function feet(v: number | null): string {
  return v === null ? "–" : `${v.toLocaleString("en-US")} ft`;
}

export function duration(min: number): string {
  const m = Math.round(min);
  return m >= 60 ? `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")} min` : `${m} min`;
}
