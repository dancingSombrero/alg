// Builds the installers: the CLI and the third-party notices first, which the
// release config puts into the bundle, then `tauri build`.
// usage: npm run bundle [-- <tauri build arguments>]
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";

const app = resolve(import.meta.dirname, "..");
const root = resolve(app, "..");
const run = (cmd: string, args: string[], cwd: string) =>
  execFileSync(cmd, args, { cwd, stdio: "inherit" });

const host = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))![1]!;
const exe = process.platform === "win32" ? ".exe" : "";
const bundled = join(app, "src-tauri/bundled");

run("cargo", ["build", "--release", "--locked", "-p", "alg-cli"], root);
mkdirSync(bundled, { recursive: true });
// Tauri looks for a sidecar under its target's name and installs it as `alg`.
copyFileSync(join(root, `target/release/alg${exe}`), join(bundled, `alg-${host}${exe}`));
run(process.execPath, [join(app, "scripts/notices.ts")], app);
run(
  process.execPath,
  [
    join(app, "node_modules/@tauri-apps/cli/tauri.js"),
    "build",
    "--config",
    join(app, "src-tauri/tauri.release.conf.json"),
    ...process.argv.slice(2),
  ],
  app,
);
