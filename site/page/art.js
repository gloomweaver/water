const clamp = (v, a = 0, b = 1) => (v < a ? a : v > b ? b : v),
  mix = (a, b, t) => a + (b - a) * t,
  step = (a, b, v) => {
    v = clamp((v - a) / (b - a));
    return v * v * (3 - 2 * v);
  };
const compile = async (s) => WebAssembly.compile(Uint8Array.from(atob(s), (c) => c.charCodeAt(0)));
// Draws the pictures. With a GPU that is quick, so the page does it in its own frame. Without one it takes longer, and workers do it, so
// that the page scrolls while they work. Each picture stays with one of them, because the water in it goes on from where it was
const WAYS = { webgpu: "WebGPU", webgl: "WebGL", cpu: "the processor" };
const art = {
  crew: [],
  glass: null,
  by: "cpu", // which of WAYS draws the page
  async start() {
    const module = (art.module = await compile(WASM.art));
    art.page = await painter(module);
    // The address can ask for another one, with ?gpu=webgpu or ?gpu=cpu
    const want = new URLSearchParams(location.search).get("gpu");
    for (const way of [WAYS[want] ? want : "webgl", "webgl", "webgpu"]) {
      if (way == "cpu") break;
      const cv = $("#glass");
      art.glass = await art.reach(way, cv);
      if (art.glass) {
        art.by = way;
        art.page.by(art.glass);
        document.documentElement.classList.add("glass");
        return;
      }
      // A canvas can only be used in one way
      cv.replaceWith(cv.cloneNode());
    }
    $("#glass").remove();
    art.crew = await staff(module);
  },
  // Something that draws on the canvas, or null if this browser cannot do that
  async reach(way, cv) {
    try {
      const glass = await { webgpu, webgl }[way](cv);
      if (!glass) return null;
      await art.page.teach(glass);
      return glass;
    } catch (e) {
      console.warn(way, e.message);
      return null;
    }
  },
  // Another worker, for a picture that takes longer to think of than to draw
  helper: () => hire(art.module).catch(() => null),
  // `who` is the number of a picture. Without a canvas for it, the pixels come back
  hang: (who, cv) => art.crew[Math.abs(who) % art.crew.length]?.hang(who, cv),
  draw: async (who, job) => (art.glass ? art.page(job) : art.crew[Math.abs(who) % art.crew.length]?.draw(who, job).catch((e) => console.error(e))),
};
const hire = (module) =>
    new Promise((ok, no) => {
      if (!HTMLCanvasElement.prototype.transferControlToOffscreen) throw 0;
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
// The workers. Without them the page does it itself
async function staff(module) {
  try {
    return await Promise.all(Array.from({ length: clamp((navigator.hardwareConcurrency || 2) - 1, 1, 3) }, () => hire(module)));
  } catch {
    return [studio(module)];
  }
}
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
