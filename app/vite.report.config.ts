// The standalone report template: report.html only, as one chunk with every
// asset inlined (Leaflet's images as data URIs), into ui/dist-report. Then
// scripts/report.ts inlines the JS and CSS into the HTML.
import { resolve } from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  root: "ui",
  base: "./",
  plugins: [react()],
  build: {
    outDir: "dist-report",
    emptyOutDir: true,
    target: "chrome105",
    assetsInlineLimit: 100_000_000,
    cssCodeSplit: false,
    modulePreload: false,
    chunkSizeWarningLimit: 2000,
    rolldownOptions: {
      input: resolve(import.meta.dirname, "ui/report.html"),
      output: { codeSplitting: false },
    },
  },
});
