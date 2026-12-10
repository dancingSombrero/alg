import { invoke, isTauri } from "@tauri-apps/api/core";

/** Version of the Rust core, or null when running in a plain browser (vite dev, tests). */
export async function coreVersion(): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke<string>("core_version");
}
