import { injectModel, injectTiles, inlineAssets, scriptJson } from "./standalone";

const BUILT = `<!doctype html><html><head><title>ADS-B track log</title>
<script type="module" crossorigin src="./assets/report-x.js"></script>
<link rel="stylesheet" crossorigin href="./assets/style-y.css">
</head><body><div id="root"></div><script type="application/json" id="alg-report"></script></body></html>`;

describe("standalone report", () => {
  const files: Record<string, string> = {
    "./assets/report-x.js": 'const s = "</script>"; run();',
    "./assets/style-y.css": "body { color: red }",
  };

  it("inlines the script and stylesheet", () => {
    const html = inlineAssets(BUILT, (p) => files[p]!);
    expect(html).toContain('<script type="module">const s = "<\\/script>"; run();</script>');
    expect(html).toContain("<style>body { color: red }</style>");
    expect(html).not.toMatch(/src=|stylesheet/);
  });

  it("refuses a template that still links assets", () => {
    const other = BUILT.replace(
      'crossorigin src="./assets/report-x.js"',
      'src="./assets/other.js"',
    );
    expect(() => inlineAssets(other, (p) => files[p] ?? "")).toThrow(/external assets/);
  });

  it("injects the model where the page reads it, safely", () => {
    const model = {
      format: "alg-report/1",
      aircraft: { title: "N1 <b> & co" },
      note: "</script><x>",
    };
    const html = injectModel(BUILT, model, "none");
    const m =
      /<script type="application\/json" id="alg-report" data-tiles="none">([^<]*)<\/script>/.exec(
        html,
      );
    expect(m).not.toBeNull();
    expect(JSON.parse(m![1]!)).toEqual(model);
    expect(html).toContain("<title>N1 &lt;b> &amp; co · track log</title>");
    expect(scriptJson("<")).toBe('"\\u003c"');
  });

  it("needs the placeholder", () => {
    expect(() => injectModel("<html></html>", {})).toThrow(/placeholder/);
  });

  it("embeds map tiles before the model", () => {
    const page = injectModel(BUILT, { aircraft: { title: "N1" } });
    const html = injectTiles(page, { "10/277/429": "iVBORw0K" });
    expect(html).toContain(
      '<script type="application/json" id="alg-tiles">{"10/277/429":"iVBORw0K"}</script><script type="application/json" id="alg-report"',
    );
    expect(() => injectTiles("<body></body>", {})).toThrow();
  });
});
