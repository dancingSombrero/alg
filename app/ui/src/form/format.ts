// Small text helpers for the form.

/** `2026-12-08T16:00:00Z` → `2026-12-08 16:00` */
export const utcText = (iso: string) => iso.replace("T", " ").replace(/:00(\.0+)?Z$/, "");

/** 4 → `4 h`; 6.5 → `6 h 30 min` */
export function hoursText(h: number): string {
  const m = Math.round(h * 60);
  return m % 60 === 0 ? `${m / 60} h` : `${Math.floor(m / 60)} h ${m % 60} min`;
}

/** Decimal units: `957 kB`, `10.4 MB`, `366.5 GB`. */
export function bytesText(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)} MB`;
  return `${Math.round(n / 1e3)} kB`;
}

const MAX_SHOWN = 40;

const norm = (s: string) => s.toLowerCase().replace(/[_/]/g, " ");

/** Zones whose name contains every word of `query`; prefix matches of the city first. */
export function matchZones(zones: string[], query: string): string[] {
  const words = norm(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return zones.slice(0, MAX_SHOWN);
  const hits = zones.filter((z) => {
    const n = norm(z);
    return words.every((w) => n.includes(w));
  });
  const q = norm(query).trim();
  const city = (z: string) => norm(z.split("/").at(-1) ?? z);
  hits.sort((a, b) => Number(!city(a).startsWith(q)) - Number(!city(b).startsWith(q)));
  return hits.slice(0, MAX_SHOWN);
}
