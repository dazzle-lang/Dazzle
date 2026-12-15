// A page whose program starts threads needs memory shared with its Web Workers, which a
// browser gives only to a page isolated across origins (T-0503). Without it the program could
// not even start, and Emscripten's own failure names neither cause nor cure, so this runs
// first and stops the page with both. Under Node there is no such isolation, and no need.
if (typeof window !== 'undefined' &&
    (typeof SharedArrayBuffer === 'undefined' || globalThis.crossOriginIsolated === false)) {
  const why =
    'This program uses threads, so its page must be served isolated across origins, ' +
    'with the headers "Cross-Origin-Opener-Policy: same-origin" and ' +
    '"Cross-Origin-Embedder-Policy: require-corp". `dz run --target web` sends them. ' +
    'On itch.io, tick "SharedArrayBuffer support" in the project\'s embed options. ' +
    'A host that cannot send them, such as GitHub Pages, cannot run this page.';
  if (typeof document !== 'undefined' && document.body) {
    const shown = document.createElement('pre');
    shown.style.whiteSpace = 'pre-wrap';
    shown.textContent = why;
    document.body.prepend(shown);
  }
  console.error(why);
  throw new Error(why);
}
