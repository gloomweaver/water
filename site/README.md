# The page about Water

`build.water` makes `public/`, which is in the repository: build it again and commit it after a change. `index.html` has everything in it and needs no server; `try.html` loads `compiler.wasm`; `preview.jpg` is what other sites show for a link.

```sh
./bootstrap.sh                                # downloads the release that the page is about
npm install --prefix target binaryen marked
WASM_OPT=target/node_modules/.bin/wasm-opt target/bootstrap/water run site/build.water
```

It runs in the top folder of the repository, with the compiler of the repository, because the release may not have all that the scripts use. The programs of the page are built by the release, those from `page/` after `bootstrap.sed` wrote them in its words.
It also needs `node`, and `clang` and `wasm-ld` from LLVM 18 or newer. `WATER`, `CLANG` and `WASM_LD` name others.

`npx wrangler deploy` in this folder puts `public/` online as a Cloudflare Worker without a script; `wrangler.jsonc` has its name.

* `programs/` has the code on the page. An excerpt is what stands between `# @name` and `# @end`. Some of the programs run in the page.
  What the compiler, the tests and the tasks print is recorded by `build.water`.
  `sorted.txt` and `sorted_bad.txt` have what `water test` prints with Z3, and `middle.txt` what the compiler asks it. If `z3` is there, the build checks that both and the proofs are still right.
* `page/` has the text, the style and the script. `art.water` draws the pictures, one after another, whenever the page asks for one.
  * A picture is a list of shapes, a `Sheet` of `ink.water`, which also has the light, the grain and the materials. `liquid.water` moves the liquid.
  * `shapes.water` has a function for each shape that gives the color of a pixel. `@shader`, a macro in `shader.water`, makes a program for the GPU of them, in GLSL for WebGL and in WGSL for WebGPU.
  * `cap Paint` in `paint.water` has two handlers: one sends the shapes to the GPU, the other calls the same functions for each pixel.
  * With a GPU all pictures that can be seen are on one canvas behind the text, drawn in the page's own frame. Without one, `painter.js` runs in workers, so that the page scrolls while they work.
  * The liquid has a worker of its own, which moves it and sends back the shapes. So with many particles the liquid gets slower, and the page does not.
  * The page uses WebGL. `?gpu=webgpu` and `?gpu=cpu` in the address change that, and the shader tab has a switch for its own picture.
  * `pixels.water` and `numbers.water` are two more macros: for pictures in the source, and for structs that are filled from the page's numbers.
* `bench.json` has the numbers of the comparison with ripgrep. The page draws and writes what is there.
* `docs.water` makes the plain pages in `public/docs` from the README, `docs/` and the comments in `std/`. They are for the release that the page is about,
  so `not_yet.water` takes out what these describe and the release does not have. `code.water` colors the code.
* `editor/colors.js` colors the code of the page and of the editor. `water run site/colors.water` checks that both give the same colors as `code.water`.
* `editor.water` makes `public/try.html`, where visitors write, check and run Water, from what is in `editor/`. The compiler is
  the one of this repository, with `editor/live.water` around it, as WebAssembly in `public/compiler.wasm`.
  A worker loads it when somebody reaches for the code. `../compiler/wasm.water` turns programs into WebAssembly there, and `wasm/alone.c` is their runtime, with `alone.js`.
  Each run has a worker of its own. A program reaches only the functions in `wasm/water.js`: output, input, clock, random numbers, files in
  memory, and the network of `editor/net.js`, which is made up and starts with the addresses of `table.json`. Macros run there, too: `live.water` gives the compiler a `Proc` that builds
  them with `wasm.water`. `editor/modules/` has what programs can import only there. For a `main` that asks for `cap canvas.Canvas`,
  `live.water` puts the one of `editor/screen.water` around it, and `editor/screen.js` draws.
* `wasm/` runs programs as WebAssembly. `wasm.c` is the runtime without an operating system, and `water.js` is what a program reaches of the page.
  `tests.water` makes a page that builds and runs the programs of the tests as the editor does, and shows which of them print something else. Try it after a change here.
* `fonts/` has OpenMono and Anton with their license, the SIL Open Font License 1.1.
