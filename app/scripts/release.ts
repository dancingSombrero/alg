// Builds everything for a release of this platform into
// target/release-artifacts/v<version>/: the installers, the CLI as a zip or
// tar.gz, THIRD-PARTY-NOTICES.txt and SHA256SUMS. See docs/RELEASING.md.
// usage: npm run release [-- --allow-dirty]
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const app = resolve(import.meta.dirname, "..");
const root = resolve(app, "..");
const text = (cmd: string, args: string[]) =>
  execFileSync(cmd, args, { cwd: root, encoding: "utf8" }).trim();
const run = (cmd: string, args: string[], cwd = root) =>
  execFileSync(cmd, args, { cwd, stdio: "inherit" });

const dirty = text("git", ["status", "--porcelain"]);
if (dirty !== "" && !process.argv.includes("--allow-dirty"))
  throw new Error(`the working tree has changes; commit them first:\n${dirty}`);

const version = /^version = "(.+)"$/m.exec(readFileSync(join(root, "Cargo.toml"), "utf8"))![1]!;
const npm = JSON.parse(readFileSync(join(app, "package.json"), "utf8")) as { version: string };
if (npm.version !== version)
  throw new Error(`Cargo.toml says ${version}, app/package.json ${npm.version}`);
const tag = process.env.GITHUB_REF_TYPE === "tag" ? process.env.GITHUB_REF_NAME : undefined;
if (tag !== undefined && tag !== `v${version}`)
  throw new Error(`the tag is ${tag}, the version ${version}`);

// Installers of earlier builds must not slip in.
const bundles = join(root, "target/release/bundle");
rmSync(bundles, { recursive: true, force: true });
run(process.execPath, [join(app, "scripts/bundle.ts")], app);

// The programs must not tell who built them (bundle.ts shortens the paths).
// The installers are compressed, so what goes into them is checked. A CI
// machine's home folder names nobody (and holds the checkout).
const suffix = process.platform === "win32" ? ".exe" : "";
for (const f of process.env.CI ? [] : ["alg", "alg-app"]) {
  const program = readFileSync(join(root, "target/release", f + suffix));
  for (const encoding of ["latin1", "utf16le"] as const)
    if (program.includes(Buffer.from(homedir(), encoding)))
      throw new Error(`${f} contains the path ${homedir()}`);
}

const out = join(root, `target/release-artifacts/v${version}`);
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

for (const kind of readdirSync(bundles))
  for (const f of readdirSync(join(bundles, kind)))
    if (/\.(exe|msi|dmg|deb|rpm|AppImage)$/.test(f))
      cpSync(join(bundles, kind, f), join(out, f.replaceAll(" ", "-")));

const host = /^host: (.+)$/m.exec(text("rustc", ["-vV"]))![1]!;
const windows = process.platform === "win32";
const exe = windows ? "alg.exe" : "alg";
const name = `alg-cli-${version}-${host}`;
const notices = join(app, "src-tauri/bundled/THIRD-PARTY-NOTICES.txt");
const stage = join(root, "target/release-artifacts", name);
rmSync(stage, { recursive: true, force: true });
mkdirSync(stage);
cpSync(join(root, "target/release", exe), join(stage, exe));
if (windows) run(process.execPath, [join(app, "scripts/sign.ts"), join(stage, exe)]);
for (const f of ["LICENSE-MIT", "LICENSE-APACHE", "README.md"])
  cpSync(join(root, f), join(stage, f));
cpSync(notices, join(stage, "THIRD-PARTY-NOTICES.txt"));
// Windows' own tar writes zip files; Git's does not.
const tar = windows ? join(process.env.SystemRoot ?? "C:\\Windows", "System32/tar.exe") : "tar";
const archive = `${name}${windows ? ".zip" : ".tar.gz"}`;
run(tar, [windows ? "-acf" : "-czf", join(out, archive), "-C", join(stage, ".."), name]);
rmSync(stage, { recursive: true });

cpSync(notices, join(out, `THIRD-PARTY-NOTICES-${host}.txt`));
const files = readdirSync(out).sort();
if (!files.some((f) => /\.(exe|dmg|deb)$/.test(f)) || !existsSync(join(out, archive)))
  throw new Error(`no installer in ${bundles}`);
const sums = files.map((f) => {
  const sha = createHash("sha256")
    .update(readFileSync(join(out, f)))
    .digest("hex");
  return `${sha}  ${f}\n`;
});
writeFileSync(join(out, "SHA256SUMS"), sums.join(""));
console.log(`\n${out}\n${sums.join("")}`);
