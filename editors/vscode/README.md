# Water for VS Code

Everything except the colors comes from the compiler itself, which the extension starts as `water lsp`.

* Errors and warnings while you type, with repairs for some of them
* Go to definition, also into the standard library; references and rename
* The type of every variable that does not say it, and the capabilities that a call gets by itself: `total(log; items)`
* Hover, completion, the parameters of a call, the outline
* `water fmt` as the formatter
* Syntax highlighting

## Install

1. [Install Water](../../README.md#install), 0.2.0 or newer.
2. Download [water.vsix](https://github.com/gloomweaver/water/releases/latest/download/water.vsix) from the latest release.
3. `code --install-extension water.vsix`, or "Extensions: Install from VSIX..." in the command palette (⇧⌘P or Ctrl+Shift+P).

If VS Code does not find `water`, put its path into the setting `water.path`. The extension is not in the marketplace, so it does not
update by itself.

To build it instead, with Node.js 22 or newer: `cd editors/vscode && npm ci && npm run package`.

## Safety

Checking a program runs its macros, in a sandbox that is still new ([SECURITY.md](../../SECURITY.md)). So the extension starts the compiler only in folders
that you trust. In others there is only highlighting.

## Other editors

Any editor with support for language servers can run `water lsp`, which speaks over standard input and output.

## Tests

`npm test` checks the colors, then starts a real VS Code with an empty profile. `WATER_BIN` names the compiler. Without a screen, use
`xvfb-run -a npm test`. The compiler's own answers are tested in `tests/editor`.
