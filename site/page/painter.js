// The pictures come from art.water, compiled to WebAssembly. This part only passes numbers in and pixels out. It runs in the page,
// and in workers, which are started with the same text.
const PICTURES = "sea liquid glasses pipe tubes tank lanes clock disk bubbles tape lift duck ripple ring".split(" ");
// One canvas for all pictures that can be seen, so that they and the page are in the same frame. Water writes the program for the GPU,
// too, and tells which shapes are in a picture
function gpu(cv) {
  const gl = cv.getContext("webgl2", { alpha: false, antialias: false, depth: false, powerPreference: "high-performance", failIfMajorPerformanceCaveat: true });
  if (!gl) return;
  const later = gl.getExtension("KHR_parallel_shader_compile"),
    size = 13, // numbers for each shape
    at = {},
    tables = ["water", "bone", "sheen", "grain", "field"].map((name) => ({ name }));
  let program, code;
  const begin = () => {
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
    // With the left upper corner of the picture at x, y
    draw(shapes, t, { x, y, w, h, wide }) {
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
  cv.addEventListener("webglcontextlost", (e) => e.preventDefault());
  cv.addEventListener("webglcontextrestored", async () => {
    begin();
    await my.ready();
    tables.forEach(({ numbers }, i) => numbers && my.table(i, numbers.wide, numbers));
  });
  return my;
}
// Draws with a GPU, or else gives pixels
async function painter(module, fast) {
  const host = waterHost({ write: (fd, b) => console.log(new TextDecoder().decode(b)) });
  let state = 0,
    room = 0,
    ask,
    cx,
    pixels,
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
    gpu: () => +!!fast,
    load: (p, n) => {
      fast?.load(new TextDecoder().decode(new Uint8Array(ex.memory.buffer, p, n)));
      return +!!fast;
    },
    table: (i, p, wide, n) => fast.table(i, wide, new Float32Array(ex.memory.buffer, p, n)),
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
  ex = (await WebAssembly.instantiate(module, { water: { ...host.imports.water, ...own } })).exports;
  host.attach(ex.memory);
  go();
  await fast?.ready();
  // Draws a picture of w by h pixels, for a place that is `wide` on the page, at the time t. It goes to the GPU or a canvas, or else
  // `pixels` has it. `took` is how many milliseconds that was
  return (what, to) => {
    const start = performance.now(),
      { pic, w, h, wide, t, numbers } = (job = what);
    ask = [PICTURES.indexOf(pic), w, h, wide, t, numbers.length, ...numbers];
    cx = to?.getContext("2d");
    pixels = null;
    state = 2;
    ex.asyncify_start_rewind(room);
    go();
    return { pixels, took: performance.now() - start };
  };
}
// Draws on the canvases that it was given, each with a number
function studio(module) {
  const paint = painter(module),
    on = [];
  return {
    hang: (who, cv) => (on[who] = cv),
    draw: async (who, job) => (await paint)(job, on[who]),
  };
}
// In a worker: first the program, then canvases and what to draw
function serve() {
  let my;
  onmessage = async ({ data: { module, who, cv, job, id } }) => {
    if (module) my = studio(module);
    else if (cv) my.hang(who, cv);
    else postMessage({ id, done: await my.draw(who, job) });
  };
}
