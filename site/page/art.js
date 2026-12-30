const clamp = (v, a = 0, b = 1) => (v < a ? a : v > b ? b : v),
  mix = (a, b, t) => a + (b - a) * t,
  step = (a, b, v) => {
    v = clamp((v - a) / (b - a));
    return v * v * (3 - 2 * v);
  };
const compile = async (s) => WebAssembly.compile(Uint8Array.from(atob(s), (c) => c.charCodeAt(0)));
// Draws the pictures in workers, so that the page scrolls while they work. Each picture stays with one of them, because the water in it
// goes on from where it was. Without workers the page draws by itself.
const art = {
  crew: [],
  async start() {
    const module = await compile(WASM.art);
    const own = () => {
      const paint = painter(module);
      return async (job) => (await paint)(job);
    };
    const hire = () =>
      new Promise((ok, no) => {
        const url = URL.createObjectURL(new Blob([$("#painter").textContent, "serve()"], { type: "text/javascript" })),
          w = new Worker(url),
          open = new Map();
        let n = 0;
        w.onerror = (e) => {
          e.preventDefault();
          no(e);
        };
        w.onmessage = ({ data }) => {
          open.get(data.id)(data.done);
          open.delete(data.id);
        };
        const draw = (job) =>
          new Promise((done) => {
            open.set(++n, done);
            w.postMessage({ id: n, job }, job.old ? [job.old] : []);
          });
        w.postMessage({ module });
        draw({ pic: "ring", w: 8, h: 8, wide: 8, t: 0, numbers: [1] }).then(() => ok(draw));
        setTimeout(no, 4000);
      });
    try {
      art.crew = await Promise.all(Array.from({ length: clamp((navigator.hardwareConcurrency || 2) - 1, 1, 3) }, hire));
    } catch {
      art.crew = [own()];
    }
  },
  // `who` picks the worker. Gives the pixels, or nothing if the browser can't
  draw: async (who, job) => art.crew.length && art.crew[who % art.crew.length](job).catch((e) => console.error(e)),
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
