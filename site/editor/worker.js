// The compiler, in a worker, so that typing never waits for it. After its first message, which says where the compiler is, each one has a
// source text and arguments, and the answer is what ../../compiler/live.water prints for them.
let module;
onmessage = async ({ data }) => {
  if (data.from) {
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
  const r = runWater(await module, { args: data.args, env: { HOME: "/" }, files: { "/main.water": data.text } });
  postMessage({ id: data.id, out: r.out, stopped: r.code ? r.err || "exit" : "" });
};
