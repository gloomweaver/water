// The pictures come from art.water, compiled to WebAssembly. This part only passes numbers in and pixels out. It runs in the page,
// and in workers, which are started with the same text.
const PICTURES = "sea liquid glasses pipe tubes tank lanes clock disk bubbles tape lift stairs duck plumbing ripple ring swell".split(" ");
// One canvas for all pictures that can be seen, so that they and the page are in the same frame. Water writes the program for the GPU,
// too, and tells which shapes are in a picture
function webgl(cv) {
  const gl = cv.getContext("webgl2", { alpha: false, antialias: false, depth: false, powerPreference: "high-performance", failIfMajorPerformanceCaveat: true });
  if (!gl) return;
  const size = 13, // numbers for each shape
    at = {},
    tables = ["water", "bone", "sheen", "grain", "field"].map((name) => ({ name }));
  let program,
    code,
    later,
    works = false;
  const begin = () => {
    // Safari forgets this one with a lost GPU
    later = gl.getExtension("KHR_parallel_shader_compile");
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  gl.clearColor(9 / 255, 9 / 255, 9 / 255, 1);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  [[4, 0], [4, 4], [4, 8], [1, 12]].forEach(([n, from], i) => {
    gl.enableVertexAttribArray(i);
    gl.vertexAttribPointer(i, n, gl.FLOAT, false, size * 4, from * 4);
    gl.vertexAttribDivisor(i, 1);
  });
  tables.forEach((it, i) => {
    it.wide = 0;
    gl.activeTexture(gl.TEXTURE0 + i);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
  });
    program = gl.createProgram();
      for (const [sort, part] of [
        [gl.VERTEX_SHADER, "layout(location=0) in vec4 at;layout(location=1) in vec4 one;layout(location=2) in vec4 two;layout(location=3) in float three;uniform vec2 size;flat out vec4 a;flat out vec4 b;flat out float c;void main(){vec2 p=mix(at.xy,at.zw,vec2(gl_VertexID&1,gl_VertexID>>1))/size*2.-1.;a=one;b=two;c=three;gl_Position=vec4(p.x,-p.y,0,1);}"],
        [gl.FRAGMENT_SHADER, `precision highp sampler2D;uniform sampler2D water,bone,sheen,grain,field;uniform vec2 from;uniform float z,t;flat in vec4 a;flat in vec4 b;flat in float c;out vec4 color;${code}\nvoid main(){color=w_paint(int(a.x),int(gl_FragCoord.x-from.x),int(from.y-gl_FragCoord.y),z,t,a.y,a.z,a.w,b.x,b.y,b.z,b.w,c,water,bone,sheen,grain,field);}`],
      ]) {
        const s = gl.createShader(sort);
        gl.shaderSource(s, "#version 300 es\nprecision highp float;precision highp int;" + part);
        gl.compileShader(s);
        gl.attachShader(program, s);
      }
      gl.linkProgram(program);
  };
  const my = {
    kind: 1,
    load(text) {
      code = text;
      begin();
    },
    // Looks now and then instead of waiting, so that the page can go on
    async ready() {
      while (later && !gl.getProgramParameter(program, later.COMPLETION_STATUS_KHR)) await new Promise((r) => setTimeout(r, 20));
      if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error(gl.getAttachedShaders(program).map((s) => gl.getShaderInfoLog(s)).join());
      gl.useProgram(program);
      for (const name of ["size", "from", "z", "t"]) at[name] = gl.getUniformLocation(program, name);
      tables.forEach(({ name }, i) => gl.uniform1i(gl.getUniformLocation(program, name), i));
      works = true;
    },
    table(i, wide, numbers) {
      const it = tables[i],
        high = numbers.length / 4 / wide;
      gl.activeTexture(gl.TEXTURE0 + i);
      if (it.wide == wide && it.high == high) gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, wide, high, gl.RGBA, gl.FLOAT, numbers);
      else gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, wide, high, 0, gl.RGBA, gl.FLOAT, numbers);
      it.wide = wide;
      it.high = high;
      if (i < 4) it.numbers = Object.assign(numbers.slice(), { wide });
    },
    // A new frame. Everything that is on it before is gone
    clear(w, h) {
      if (cv.width != w || cv.height != h) {
        cv.width = w;
        cv.height = h;
      }
      gl.clear(gl.COLOR_BUFFER_BIT);
    },
    end() {},
    // With the left upper corner of the picture at x, y
    draw(shapes, t, { x, y, w, h, wide }) {
      if (!works) return;
      gl.viewport(x, cv.height - y - h, w, h);
      gl.uniform2f(at.size, w, h);
      gl.uniform2f(at.from, x, cv.height - y);
      gl.uniform1f(at.z, w / wide);
      gl.uniform1f(at.t, t);
      gl.bufferData(gl.ARRAY_BUFFER, shapes, gl.STREAM_DRAW);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, shapes.length / size);
    },
  };
  // A computer can lose its GPU for a moment, when it wakes up for example
  cv.addEventListener("webglcontextlost", (e) => {
    e.preventDefault();
    works = false;
  });
  cv.addEventListener("webglcontextrestored", async () => {
    begin();
    await my.ready();
    tables.forEach(({ numbers }, i) => numbers && my.table(i, numbers.wide, numbers));
    dispatchEvent(new Event("resize")); // a page without motion has to draw once more
  });
  return my;
}
// The same with WebGPU. What a frame needs is collected, and goes to the GPU at its end
async function webgpu(cv) {
  // It gives one device, and after that is lost a new one is needed
  const find = () => navigator.gpu?.requestAdapter({ powerPreference: "high-performance" });
  let adapter = await find();
  if (!adapter || adapter.info?.isFallbackAdapter) return;
  const cx = cv.getContext("webgpu"),
    format = navigator.gpu.getPreferredCanvasFormat(),
    size = 13, // numbers for each shape
    most = 40960, // shapes in a frame. A dot for each particle is one
    slot = 64, // numbers between what two pictures are told, since the GPU wants 256 bytes
    room = new Float32Array(most * size),
    told = new Float32Array(16 * slot),
    fixed = []; // the tables that all pictures use
  let device,
    pipeline,
    code,
    shapes,
    places,
    list = [],
    fields = {}; // a table of its own for each picture, because all of them are drawn at the end
  const begin = async () => {
    device = await adapter.requestDevice();
    cx.configure({ device, format, alphaMode: "opaque" });
    shapes = device.createBuffer({ size: room.byteLength, usage: GPUBufferUsage.VERTEX | GPUBufferUsage.COPY_DST });
    places = device.createBuffer({ size: told.byteLength, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
    const module = device.createShaderModule({
        code: `struct Place{size:vec2f,start:vec2f,z:f32,t:f32}
struct Shape{@builtin(position) p:vec4f,@location(0) @interpolate(flat) a:vec4f,@location(1) @interpolate(flat) b:vec4f,@location(2) @interpolate(flat) c:f32}
@group(0) @binding(0) var<uniform> place:Place;
@group(0) @binding(1) var water:texture_2d<f32>;
@group(0) @binding(2) var bone:texture_2d<f32>;
@group(0) @binding(3) var sheen:texture_2d<f32>;
@group(0) @binding(4) var grain:texture_2d<f32>;
@group(0) @binding(5) var field:texture_2d<f32>;
${code}
@vertex fn corners(@builtin(vertex_index) n:u32,@location(0) at:vec4f,@location(1) a:vec4f,@location(2) b:vec4f,@location(3) c:f32)->Shape{
let p=(place.start+mix(at.xy,at.zw,vec2f(f32(n&1),f32(n>>1))))/place.size*2-1;return Shape(vec4f(p.x,-p.y,0,1),a,b,c);}
@fragment fn pixel(s:Shape)->@location(0) vec4f{let p=vec2i(floor(s.p.xy-place.start));
return w_paint(i32(s.a.x),p.x,p.y,place.z,place.t,s.a.y,s.a.z,s.a.w,s.b.x,s.b.y,s.b.z,s.b.w,s.c,water,bone,sheen,grain,field);}`,
      }),
      both = GPUShaderStage.VERTEX | GPUShaderStage.FRAGMENT,
      layout = device.createBindGroupLayout({
        entries: [0, 1, 2, 3, 4, 5].map((binding) =>
          binding
            ? { binding, visibility: GPUShaderStage.FRAGMENT, texture: { sampleType: "unfilterable-float" } }
            : { binding, visibility: both, buffer: { hasDynamicOffset: true, minBindingSize: 24 } },
        ),
      }),
      over = { srcFactor: "one", dstFactor: "one-minus-src-alpha" };
    pipeline = await device.createRenderPipelineAsync({
      layout: device.createPipelineLayout({ bindGroupLayouts: [layout] }),
      vertex: {
        module,
        buffers: [
          {
            arrayStride: size * 4,
            stepMode: "instance",
            attributes: [0, 1, 2, 3].map((i) => ({ shaderLocation: i, offset: i * 16, format: i < 3 ? "float32x4" : "float32" })),
          },
        ],
      },
      fragment: { module, targets: [{ format, blend: { color: over, alpha: over } }] },
      primitive: { topology: "triangle-strip" },
    });
  };
  const fill = (old, wide, numbers) => {
    const high = numbers.length / 4 / wide;
    if (old?.wide != wide || old.high != high || old.device != device) {
      old?.on?.destroy();
      const on = device.createTexture({ size: [wide, high], format: "rgba32float", usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST });
      old = { on, wide, high, device, view: on.createView() };
    }
    device.queue.writeTexture({ texture: old.on }, numbers, { bytesPerRow: wide * 16 }, [wide, high]);
    return old;
  };
  let field; // what the next picture brings
  const my = {
    kind: 2,
    load: (text) => (code = text),
    async ready() {
      await begin();
      fixed.forEach((it, i) => (fixed[i] = { ...it, ...fill(null, it.wide, it.numbers) }));
      device.lost.then(async ({ reason }) => {
        if (reason == "destroyed") return;
        pipeline = null;
        fields = {};
        adapter = await find();
        await my.ready();
        dispatchEvent(new Event("resize"));
      });
    },
    table(i, wide, numbers) {
      if (i < 4) fixed[i] = { wide, numbers: numbers.slice() };
      else field = { wide, numbers };
    },
    clear(w, h) {
      if (cv.width != w || cv.height != h) {
        cv.width = w;
        cv.height = h;
      }
      list = [];
      list.count = 0;
    },
    draw(all, t, { pic, x, y, w, h, wide }) {
      const count = all.length / size;
      if (!pipeline || list.count + count > most) return;
      room.set(all, list.count * size);
      told.set([cv.width, cv.height, x, y, w / wide, t], list.length * slot);
      const old = fields[pic],
        now = field ? fill(old, field.wide, field.numbers) : (old ?? { view: fixed[0].view });
      field = null;
      if (now != old || !now.group) {
        now.group = device.createBindGroup({
          layout: pipeline.getBindGroupLayout(0),
          entries: [{ buffer: places, size: 24 }, ...fixed.map((f) => f.view), now.view].map((resource, binding) => ({ binding, resource })),
        });
        fields[pic] = now;
      }
      const left = clip(x, cv.width),
        top = clip(y, cv.height);
      list.push({ group: now.group, from: list.count, count, cut: [left, top, clip(x + w, cv.width) - left, clip(y + h, cv.height) - top] });
      list.count += count;
    },
    end() {
      if (!pipeline) return;
      device.queue.writeBuffer(shapes, 0, room, 0, list.count * size);
      device.queue.writeBuffer(places, 0, told, 0, list.length * slot);
      const todo = device.createCommandEncoder(),
        on = todo.beginRenderPass({
          colorAttachments: [{ view: cx.getCurrentTexture().createView(), clearValue: [9 / 255, 9 / 255, 9 / 255, 1], loadOp: "clear", storeOp: "store" }],
        });
      on.setPipeline(pipeline);
      on.setVertexBuffer(0, shapes);
      list.forEach(({ group, from, count, cut }, i) => {
        if (cut[2] <= 0 || cut[3] <= 0) return;
        on.setBindGroup(0, group, [i * slot * 4]);
        on.setScissorRect(...cut);
        on.draw(4, count, 0, from);
      });
      on.end();
      device.queue.submit([todo.finish()]);
    },
  };
  return my;
}
const clip = (v, most) => Math.max(0, Math.min(most, v));
// Draws with a GPU, or else gives pixels. `paint.by` changes who draws, and what the pictures remember stays
async function painter(module) {
  const programs = [],
    tables = [];
  let fast = null,
    state = 0,
    room = 0,
    ask,
    cx,
    pixels,
    count,
    job,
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
    // 1 is WebGL, 2 is WebGPU
    by: () => fast?.kind ?? 0,
    load: (by, p, n) => (programs[by] = new TextDecoder().decode(new Uint8Array(ex.memory.buffer, p, n))),
    table: (i, p, wide, n) => {
      const all = new Float32Array(ex.memory.buffer, p, n);
      if (i < 4) tables[i] = [i, wide, all.slice()];
      else fast.table(i, wide, all);
    },
    tell: (n) => (count = n),
    draw: (p, n, t) => fast.draw(new Float32Array(ex.memory.buffer, p, n), t, job),
    show: (p, w, h) => {
      const now = new Uint8ClampedArray(ex.memory.buffer, p, w * h * 4);
      if (!cx) return (pixels = now.slice());
      const cv = cx.canvas;
      if (cv.width != w || cv.height != h) {
        cv.width = w;
        cv.height = h;
      }
      cx.putImageData(new ImageData(now, w, h), 0, 0);
    },
  };
  const go = () => {
    ex.main();
    if (state == 1) {
      state = 0;
      ex.asyncify_stop_unwind();
    }
  };
  const begin = ({ host, instance }) => {
    ex = instance.exports;
    host.attach(ex.memory);
    state = 0;
    go();
  };
  const imports = () => {
    const host = waterHost({ write: (fd, b) => console.log(new TextDecoder().decode(b)) });
    return { host, all: { water: { ...host.imports.water, ...own } } };
  };
  const first = imports();
  begin({ host: first.host, instance: await WebAssembly.instantiate(module, first.all) });
  // A mistake in one picture must not stop all of them: the program begins again, and after five times without that picture
  const wrong = {};
  const again = (pic, e) => {
    console.warn(pic, "begins again:", e.message);
    wrong[pic] = (wrong[pic] ?? 0) + 1;
    const { host, all } = imports();
    begin({ host, instance: new WebAssembly.Instance(module, all) });
    return { took: 0 };
  };
  // Draws a picture of w by h pixels, for a place that is `wide` on the page, at the time t. It goes to the GPU or a canvas, or else
  // `pixels` has it. `took` is how many milliseconds that was, and `count` how many particles the liquid has
  const paint = (what, to) => {
    if (wrong[what.pic] > 5) return { took: 0 };
    const start = performance.now(),
      { pic, w, h, wide, t, numbers } = (job = what);
    ask = [PICTURES.indexOf(pic), w, h, wide, t, numbers.length, ...numbers];
    cx = to?.getContext("2d");
    pixels = null;
    state = 2;
    try {
      ex.asyncify_start_rewind(room);
      go();
    } catch (e) {
      return again(pic, e);
    }
    return { pixels, count, took: performance.now() - start };
  };
  paint.by = (one) => (fast = one);
  paint.teach = async (one) => {
    one.load(programs[one.kind]);
    for (const table of tables) one.table(...table);
    await one.ready();
  };
  return paint;
}
// Draws nothing, and keeps what a GPU would get. The page gives it to its own one later
const keeper = () => ({
  kind: 1,
  table(i, wide, numbers) {
    this.field = { wide, numbers: numbers.slice() };
  },
  draw(shapes) {
    this.shapes = shapes.slice();
  },
});
// Draws on the canvases that it was given, each with a number
function studio(module) {
  const paint = painter(module),
    on = [];
  return {
    hang: (who, cv) => (on[who] = cv),
    draw: async (who, job) => (await paint)(job, on[who]),
    async keep(job) {
      const kept = keeper(),
        p = await paint;
      p.by(kept);
      const { took, count } = p(job);
      p.by(null);
      return { shapes: kept.shapes, field: kept.field, took, count };
    },
  };
}
// In a worker: first the program, then canvases and what to draw
function serve() {
  let my;
  onmessage = async ({ data: { module, who, cv, job, id } }) => {
    if (module) my = studio(module);
    else if (cv) my.hang(who, cv);
    else {
      const done = await (job.keep ? my.keep(job) : my.draw(who, job));
      postMessage({ id, done }, [done.shapes, done.field?.numbers].flatMap((it) => it?.buffer ?? []));
    }
  };
}
