// Standalone report HTML: the single-file report template (JS and CSS inlined
// by `npm run build:report`) with a model injected. Used by scripts/report.ts
// and, in P4, mirrored by the Tauri shell.

/** Inlines the built page's module script and stylesheets into the HTML. */
export function inlineAssets(html: string, read: (path: string) => string): string {
  let out = html.replace(
    /<script type="module" crossorigin src="([^"]+)"><\/script>/g,
    (_, src: string) =>
      `<script type="module">${read(src).replace(/<\/script/gi, "<\\/script")}</script>`,
  );
  out = out.replace(
    /<link rel="stylesheet" crossorigin href="([^"]+)">/g,
    (_, href: string) => `<style>${read(href).replace(/<\/style/gi, "<\\/style")}</style>`,
  );
  if (/<script[^>]+src=|<link[^>]+stylesheet/.test(out)) {
    throw new Error("the report template still references external assets");
  }
  return out;
}

/** JSON safe inside a <script> element (read with JSON.parse, never run as code). */
export function scriptJson(model: unknown): string {
  return JSON.stringify(model).replace(/</g, "\\u003c");
}

const PLACEHOLDER = /<script type="application\/json" id="alg-report"><\/script>/;

/** Puts `model` (and the tiles choice) into the template's placeholder. */
export function injectModel(
  template: string,
  model: unknown,
  tiles: "osm" | "none" = "osm",
): string {
  if (!PLACEHOLDER.test(template)) throw new Error("the report template has no model placeholder");
  const title = (model as { aircraft?: { title?: string } }).aircraft?.title;
  let html = template.replace(
    PLACEHOLDER,
    () =>
      `<script type="application/json" id="alg-report" data-tiles="${tiles}">${scriptJson(model)}</script>`,
  );
  if (title) {
    const esc = title.replace(/&/g, "&amp;").replace(/</g, "&lt;");
    html = html.replace(/<title>[^<]*<\/title>/, () => `<title>${esc} · track log</title>`);
  }
  return html;
}

/** Map tiles embedded in a saved page, by `z/x/y`: base64 PNG. */
export type TileSet = Record<string, string>;

const MODEL_SCRIPT = '<script type="application/json" id="alg-report"';

/** Puts `tiles` into a page that has its model injected, so the saved page's
 * maps show without asking the tile server (which refuses pages opened from
 * disk). The app (`commands::save_html`) does the same in Rust. */
export function injectTiles(html: string, tiles: TileSet): string {
  const at = html.indexOf(MODEL_SCRIPT);
  if (at < 0) throw new Error("the page has no report model");
  const block = `<script type="application/json" id="alg-tiles">${scriptJson(tiles)}</script>`;
  return html.slice(0, at) + block + html.slice(at);
}
