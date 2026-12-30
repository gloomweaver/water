# Water for VS Code

Everything except the colors comes from the compiler itself, which the extension starts as `water lsp`.

* Errors and warnings while you type, with repairs for some of them
* Go to definition, also into the standard library; references and rename
* The type of every variable that does not say it, and the capabilities that a call gets by itself: `total(log; items)`
* Hover, completion, the parameters of a call, the outline
* `water fmt` as the formatter
* Syntax highlighting

## Install

It is not in the marketplace. With Node.js 22 or newer:

```sh
cd editors/vscode
npm ci
npm run package
code --install-extension water-*.vsix
```

`water` has to be on your `PATH`, or its place in the setting `water.path`. It has to be new enough to know `water lsp`.

## Safety

Checking a program runs its macros, with all your rights ([SECURITY.md](../../SECURITY.md)). So the extension starts the compiler only in folders
that you trust. In others there is only highlighting.

## Other editors

Any editor with support for language servers can run `water lsp`, which speaks over standard input and output.

## Tests

`npm test` checks the colors, then starts a real VS Code with an empty profile. `WATER_BIN` names the compiler. Without a screen, use
`xvfb-run -a npm test`. The compiler's own answers are tested in `tests/editor`.
