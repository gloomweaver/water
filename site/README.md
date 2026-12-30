# The page about Water

`build.py` makes one file of it, `target/site/index.html`, which needs no server.

```sh
./bootstrap.sh                                # downloads the release that the page is about
npm install --prefix target binaryen
WASM_OPT=target/node_modules/.bin/wasm-opt site/build.py
```

It also needs `python3`, and `clang` and `wasm-ld` from LLVM 18 or newer. `WATER`, `CLANG` and `WASM_LD` name others.

* `programs/` has the code on the page. An excerpt is what stands between `# @name` and `# @end`. Some of the programs run in the page.
  What the compiler, the tests and the tasks print is recorded by `build.py`.
* `page/` has the text, the style and the script. `art.water` draws the pictures: a function from a point to a dot for each.
  `liquid.water` moves and draws the liquid.
* `wasm/` runs programs as WebAssembly. `wasm.c` is the runtime without an operating system, and `water.js` is what a program reaches of the page.
* `fonts/` has OpenMono and Anton with their license, the SIL Open Font License 1.1.
