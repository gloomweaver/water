// Runs the compiler once: `args` are for live.water, `kept` holds the programs of macros between the runs, and MODULES
// has the files that stand next to the text. ../editor.water uses this, too.
function compile(compiler, runtime, text, args, kept) {
  const files = new WaterFiles({ ...MODULES, "/main.water": text, ...Object.fromEntries(kept) });
  const env = { HOME: "/", XDG_CACHE_HOME: "/cache", WATER_BACKEND: "cranelift", WATER_CRANELIFT: "ir", CC: "cc" };
  const r = runWater(compiler, { args, env, files, programs: new WaterPrograms(runtime, files) });
  // Each change to a macro makes a new one
  if (kept.size > 200) kept.clear();
  for (const [p, bytes] of files.files) if (p.startsWith("/cache/")) kept.set(p, bytes);
  return { out: r.out, program: files.files.get("/main.wasm"), stopped: r.code ? r.err || "exit" : "" };
}
