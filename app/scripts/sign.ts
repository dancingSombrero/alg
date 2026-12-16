// Signs one file of a Windows bundle (tauri.release.conf.json, signCommand).
// Runs the command in ALG_SIGN_COMMAND, a JSON array in which "%1" is the file;
// without it the file stays unsigned. See docs/RELEASING.md.
import { spawnSync } from "node:child_process";

const file = process.argv[2];
if (!file) throw new Error("usage: node sign.ts <file>");
const command = process.env.ALG_SIGN_COMMAND;
if (!command) {
  console.log(`not signed (ALG_SIGN_COMMAND is not set): ${file}`);
} else {
  const [cmd, ...args] = JSON.parse(command) as string[];
  if (!cmd) throw new Error("ALG_SIGN_COMMAND is empty");
  const r = spawnSync(
    cmd,
    args.map((a) => (a === "%1" ? file : a)),
    { stdio: "inherit" },
  );
  if (r.error) throw r.error;
  process.exitCode = r.status ?? 1;
}
