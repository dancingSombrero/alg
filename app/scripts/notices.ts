// Writes THIRD-PARTY-NOTICES.txt: every Rust crate and npm package that goes
// into ALG, with its licence texts, read from the local cargo registry and
// node_modules. usage: node scripts/notices.ts [out]
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

interface Package {
  name: string;
  version: string;
  licence: string;
  source: string;
  dir: string;
}

interface Metadata {
  packages: {
    id: string;
    name: string;
    version: string;
    license: string | null;
    repository: string | null;
    source: string | null;
    manifest_path: string;
  }[];
  resolve: {
    nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[];
  };
}

const app = resolve(import.meta.dirname, "..");
const root = resolve(app, "..");

/** The crates linked into the app and the CLI (no build or dev dependencies). */
function crates(target: string): Package[] {
  const args = ["metadata", "--format-version", "1", "--locked", "--filter-platform", target];
  const meta = JSON.parse(
    execFileSync("cargo", args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 }),
  ) as Metadata;
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set<string>();
  const todo = meta.packages
    .filter((p) => p.name === "alg-app" || p.name === "alg-cli")
    .map((p) => p.id);
  for (let id = todo.pop(); id !== undefined; id = todo.pop()) {
    if (seen.has(id)) continue;
    seen.add(id);
    for (const d of nodes.get(id)?.deps ?? [])
      if (d.dep_kinds.some((k) => k.kind === null)) todo.push(d.pkg);
  }
  return meta.packages
    .filter((p) => seen.has(p.id) && p.source !== null)
    .map((p) => ({
      name: p.name,
      version: p.version,
      licence: p.license ?? "",
      source: p.repository ?? `https://crates.io/crates/${p.name}`,
      dir: dirname(p.manifest_path),
    }));
}

/** The npm packages the UI is built from (no dev dependencies). */
function npmPackages(): Package[] {
  const lock = JSON.parse(readFileSync(join(app, "package-lock.json"), "utf8")) as {
    packages: Record<string, { version: string; dev?: boolean; license?: string }>;
  };
  return Object.entries(lock.packages)
    .filter(([path, p]) => path !== "" && !p.dev)
    .map(([path, p]) => {
      const name = path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
      return {
        name,
        version: p.version,
        licence: p.license ?? "",
        source: `https://www.npmjs.com/package/${name}`,
        dir: join(app, path),
      };
    });
}

function licenceTexts(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true })
    .filter((f) => f.isFile() && /^(licen[cs]e|copying|notice|unlicense)/i.test(f.name))
    .map((f) => readFileSync(join(dir, f.name), "utf8").replace(/\r\n/g, "\n").trim())
    .filter((t) => t !== "");
}

const host = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))![1]!;
const out = resolve(process.argv[2] ?? join(app, "src-tauri/bundled/THIRD-PARTY-NOTICES.txt"));

const label = (p: Package) => `${p.name} ${p.version}`;
const packages = [...crates(host), ...npmPackages()].sort((a, b) =>
  label(a) < label(b) ? -1 : label(a) > label(b) ? 1 : 0,
);
const unknown = packages.filter((p) => p.licence === "");
if (unknown.length > 0) throw new Error(`no licence given by: ${unknown.map(label).join(", ")}`);

// Each text once, with the packages that carry it.
const texts = new Map<string, string[]>();
const without: string[] = [];
for (const p of packages) {
  const own = licenceTexts(p.dir);
  if (own.length === 0) without.push(`${label(p)} (${p.licence})`);
  for (const t of own) texts.set(t, [...(texts.get(t) ?? []), label(p)]);
}

const rule = "=".repeat(78);
mkdirSync(dirname(out), { recursive: true });
writeFileSync(
  out,
  [
    "THIRD-PARTY NOTICES",
    "",
    "ALG (ADS-B Log Generator) is licensed under MIT OR Apache-2.0. It contains the",
    "software listed here, under the licences given, with the source at the address",
    "shown. The licence texts that the packages carry follow the list.",
    "",
    ...packages.map((p) => `${label(p)}: ${p.licence}\n    ${p.source}`),
    "",
    "These packages carry no licence text of their own; the licence named in the list",
    `applies: ${without.join(", ")}.`,
    "",
    ...[...texts].flatMap(([text, users]) => [rule, users.join(", "), rule, "", text, ""]),
  ].join("\n"),
);
console.log(`${packages.length} packages, ${texts.size} licence texts: ${out}`);
