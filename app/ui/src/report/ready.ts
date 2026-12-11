// Readiness for printing: the page sets `data-ready` on <body> once every part
// that loads asynchronously (map tiles, charts) has reported done. Headless
// PDF rendering waits for it.

const pending = new Set<string>();
let started = false;

function update() {
  if (started && pending.size === 0) document.body.dataset.ready = "1";
  else delete document.body.dataset.ready;
}

/** Registers a part; call the returned function when it is done. */
export function waitFor(name: string): () => void {
  pending.add(name);
  update();
  return () => {
    pending.delete(name);
    update();
  };
}

/** Called once the page has rendered and every part has registered. */
export function rendered() {
  started = true;
  update();
}
