/// <reference types="vitest/config" />
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { inlineAssets } from "./ui/src/report/standalone.ts";

const STANDALONE = "report-standalone.html";

/** The single-file report template (from `npm run build:report`), served in
 * development and emitted beside the app, for saving reports as HTML. */
function standaloneReport(): Plugin {
  const dir = resolve(import.meta.dirname, "ui/dist-report");
  const template = () =>
    inlineAssets(readFileSync(resolve(dir, "report.html"), "utf8"), (p) =>
      readFileSync(resolve(dir, p), "utf8"),
    );
  return {
    name: "alg-standalone-report",
    configureServer(server) {
      server.middlewares.use(`/${STANDALONE}`, (_req, res) => {
        try {
          res.setHeader("Content-Type", "text/html; charset=utf-8");
          res.end(template());
        } catch (e) {
          res.statusCode = 404;
          res.end(`run npm run build:report first (${String(e)})`);
        }
      });
    },
    generateBundle() {
      this.emitFile({ type: "asset", fileName: STANDALONE, source: template() });
    },
  };
}

// Tauri expects a fixed dev-server port and fails if it is taken.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  root: "ui",
  // Relative asset URLs, so the built report page also works from a file.
  base: "./",
  plugins: [react(), standaloneReport()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // The app, and the report page (DESIGN.md, "Track log report").
    rollupOptions: {
      input: {
        main: resolve(import.meta.dirname, "ui/index.html"),
        report: resolve(import.meta.dirname, "ui/report.html"),
      },
    },
    target: process.env.TAURI_ENV_PLATFORM === "windows" ? "chrome105" : "safari15",
    minify: !process.env.TAURI_ENV_DEBUG,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
  test: {
    environment: "jsdom",
    setupFiles: ["./src/test-setup.ts"],
    globals: true,
  },
});
