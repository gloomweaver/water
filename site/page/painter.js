// The pictures come from art.water, compiled to WebAssembly. This part only passes numbers in and pixels out. It runs in the page,
// and in workers, which are started with the same text.
const PICTURES = "sea liquid glasses pipe tubes tank lanes clock disk bubbles tape lift duck ripple ring".split(" ");
async function painter(module) {
  const host = waterHost({ write: (fd, b) => console.log(new TextDecoder().decode(b)) });
  let state = 0,
    room = 0,
    ask,
    to,
    ex;
  // art.water waits inside of `next` until the page wants a picture. Leaving it and coming back is Binaryen's `asyncify`
  const own = {
    next: () => {
      if (state == 2) {
        ex.asyncify_stop_rewind();
        state = 0;
        return ask[0];
      }
      state = 1;
      ex.asyncify_start_unwind((room = ex.waiting()));
      return 0;
    },
    number: (i) => ask[i + 1] ?? 0,
    show: (p, w, h) => to.set(new Uint32Array(ex.memory.buffer, p, w * h)),
  };
  const go = () => {
    ex.main();
    if (state == 1) {
      state = 0;
      ex.asyncify_stop_unwind();
    }
  };
  ex = (await WebAssembly.instantiate(module, { water: { ...host.imports.water, ...own } })).exports;
  host.attach(ex.memory);
  go();
  // Draws a picture of w by h pixels, for a place that is `wide` on the page, at the time t. `old` is a buffer to use again.
  // Gives the pixels, and how many milliseconds they took
  return ({ pic, w, h, wide, t, numbers, old }) => {
    const start = performance.now(),
      pixels = old?.byteLength == w * h * 4 ? old : new ArrayBuffer(w * h * 4);
    ask = [PICTURES.indexOf(pic), w, h, wide, t, numbers.length, ...numbers];
    to = new Uint32Array(pixels);
    state = 2;
    ex.asyncify_start_rewind(room);
    go();
    return { pixels, w, h, took: performance.now() - start };
  };
}
// In a worker: first the program, then what to draw
function serve() {
  let paint;
  onmessage = async ({ data }) => {
    if (data.module) return (paint = painter(data.module));
    const done = (await paint)(data.job);
    postMessage({ id: data.id, done }, [done.pixels]);
  };
}
