// Builds and runs one program, see ../tests.water
onmessage = async ({ data: { compiler, runtime, code } }) => {
  const built = compile(compiler, runtime, code, ["build"], new Map());
  if (built.stopped || !built.program) return postMessage({ out: "", err: built.stopped || JSON.parse(built.out).said });
  const got = ["", ""], dec = [new TextDecoder(), new TextDecoder()];
  const write = (fd, bytes) => { got[fd - 1] += dec[fd - 1].decode(bytes, { stream: true }); };
  const r = await runAlone(runtime, built.program, { args: [], env: {}, files: new WaterFiles({ "/tmp/empty": "" }), net: new WaterNet(new Map(), () => {}), write });
  postMessage({ out: got[0], err: got[1] + (r.stopped ?? "") });
};
