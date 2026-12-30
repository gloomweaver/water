// The pictures come from art.water, compiled to WebAssembly. This part only passes numbers in and pixels out.
const clamp = (v, a = 0, b = 1) => (v < a ? a : v > b ? b : v),
  mix = (a, b, t) => a + (b - a) * t,
  step = (a, b, v) => {
    v = clamp((v - a) / (b - a));
    return v * v * (3 - 2 * v);
  };
const compile = async (s) => WebAssembly.compile(Uint8Array.from(atob(s), (c) => c.charCodeAt(0)));
const PIC = Object.fromEntries("sea liquid glasses pipe tubes tank lanes clock disk bubbles tape lift duck ripple ring".split(" ").map((n, i) => [n, i]));
const art = {
  ex: null,
  ask: null,
  to: null,
  async start() {
    const host = waterHost({ write: (fd, b) => console.log(new TextDecoder().decode(b)) });
    let state = 0,
      room = 0;
    // art.water waits inside of `next` until the page wants a picture. Leaving it and coming back is Binaryen's `asyncify`
    const own = {
      next: () => {
        if (state == 2) {
          art.ex.asyncify_stop_rewind();
          state = 0;
          return art.ask[0];
        }
        state = 1;
        art.ex.asyncify_start_unwind((room = art.ex.waiting()));
        return 0;
      },
      number: (i) => art.ask[i + 1] ?? 0,
      show: (p, w, h) => art.to.set(new Uint32Array(art.ex.memory.buffer, p, w * h)),
    };
    const i = await WebAssembly.instantiate(await compile(WASM.art), { water: { ...host.imports.water, ...own } });
    const go = () => {
      i.exports.main();
      if (state == 1) {
        state = 0;
        i.exports.asyncify_stop_unwind();
      }
    };
    art.ex = i.exports;
    host.attach(art.ex.memory);
    go();
    art.run = () => {
      state = 2;
      art.ex.asyncify_start_rewind(room);
      go();
    };
  },
  // Draws a picture of w by h pixels, for a place that is `wide` on the page, at the time t into `to`, a list of w*h colors
  draw(name, to, w, h, wide, t, s) {
    if (!art.run) return false;
    art.ask = [PIC[name], w, h, wide, t, s.length, ...s];
    art.to = to;
    try {
      art.run();
      return true;
    } catch (e) {
      console.error(e);
      art.run = null;
      return false;
    }
  },
};
// The programs whose code is on the page. They are compiled when they are needed first
const mods = {};
const run = async (name, args, files) => {
  try {
    return runWater(await (mods[name] ??= compile(WASM[name])), { args, files });
  } catch (e) {
    console.error(e);
    return null;
  }
};
