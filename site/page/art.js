const clamp = (v, a = 0, b = 1) => (v < a ? a : v > b ? b : v),
  mix = (a, b, t) => a + (b - a) * t,
  step = (a, b, v) => {
    v = clamp((v - a) / (b - a));
    return v * v * (3 - 2 * v);
  };
const compile = async (s) => WebAssembly.compile(Uint8Array.from(atob(s), (c) => c.charCodeAt(0)));
// Draws the pictures. With a GPU that is quick, so the page does it in its own frame. Without one it takes longer, and workers do it, so
// that the page scrolls while they work. Each picture stays with one of them, because the water in it goes on from where it was
const art = {
  crew: [],
  glass: null,
  async start() {
    const module = await compile(WASM.art),
      cv = $("#glass");
    try {
      const glass = gpu(cv);
      if (glass) {
        art.paint = await painter(module, glass);
        art.glass = glass;
        document.documentElement.classList.add("glass");
        return;
      }
    } catch (e) {
      console.warn("no GPU:", e.message);
    }
    cv.remove();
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
        const my = {
          hang(who, canvas) {
            const cv = canvas.transferControlToOffscreen();
            w.postMessage({ who, cv }, [cv]);
          },
          draw: (who, job) =>
            new Promise((done) => {
              open.set(++n, done);
              w.postMessage({ id: n, who, job });
            }),
        };
        w.postMessage({ module });
        my.draw(-1, { pic: "ring", w: 8, h: 8, wide: 8, t: 0, numbers: [1] }).then(() => ok(my));
        setTimeout(no, 4000);
      });
    try {
      if (!HTMLCanvasElement.prototype.transferControlToOffscreen) throw 0;
      art.crew = await Promise.all(Array.from({ length: clamp((navigator.hardwareConcurrency || 2) - 1, 1, 3) }, hire));
    } catch {
      art.crew = [studio(module)];
    }
  },
  // `who` is the number of a picture. Without a canvas for it, the pixels come back
  hang: (who, cv) => art.crew[Math.abs(who) % art.crew.length]?.hang(who, cv),
  draw: async (who, job) => (art.glass ? art.paint(job) : art.crew[Math.abs(who) % art.crew.length]?.draw(who, job).catch((e) => console.error(e))),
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
