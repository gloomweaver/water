// The compiler, in a worker, so that typing never waits for it. After its first message, which says where the compiler is, each one has a
// source text and arguments, and the answer is what live.water prints for them, and the program if it wrote one.
let module, runtime;
const kept = new Map(); // programs of macros
onmessage = async ({ data }) => {
  if (data.from) {
    runtime = WebAssembly.compile(Uint8Array.from(atob(data.runtime), (c) => c.charCodeAt(0)));
    module = (async () => {
      const get = async () => {
        const r = await fetch(data.from);
        if (!r.ok) throw new Error(`${r.status} for ${data.from}`);
        return r;
      };
      // Compiles while it loads, if the server says that it is WebAssembly
      return WebAssembly.compileStreaming(get()).catch(async () => WebAssembly.compile(await (await get()).arrayBuffer()));
    })();
    module.then(() => postMessage({ ready: true }), (e) => postMessage({ failed: String(e.message ?? e) }));
    return;
  }
  postMessage(compile(await module, await runtime, data.text, data.args, kept));
};
