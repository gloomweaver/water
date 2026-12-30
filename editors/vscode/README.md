# Water for VS Code

Everything except the colors comes from the compiler itself, which the extension starts as `water lsp`.

* Errors and warnings while you type, with repairs for some of them
* Go to definition, also into the standard library; references and rename
* The type of every variable that does not say it, and the capabilities that a call gets by itself: `total(items, log)`
* Hover, completion, the parameters of a call, the outline
* What a macro stands for: "Water: Expand Macro" shows the code of the call at the cursor beside it, and hovering over the call shows the start
* `water fmt` as the formatter
* Debugging: breakpoints, steps, and values as Water writes them
* Syntax highlighting

## Install

1. [Install Water](../../README.md#install), 0.3.0 or newer.
2. Download [water.vsix](https://github.com/gloomweaver/water/releases/latest/download/water.vsix) from the latest release.
3. `code --install-extension water.vsix`, or "Extensions: Install from VSIX..." in the command palette (⇧⌘P or Ctrl+Shift+P).

If VS Code does not find `water`, put its path into the setting `water.path`. The extension is not in the marketplace, so it does not
update by itself.

To build it instead, with Node.js 22 or newer: `cd editors/vscode && npm ci && npm run package`.

## Debugging

Click left of a line number for a breakpoint, and press F5. Above `main` and each test there are also "Run" and "Debug". No `launch.json` is needed.

It needs `clang` and `lldb-dap`, both from LLVM:

* **macOS:** `xcode-select --install` has both.
* **Ubuntu, Debian:** `sudo apt install clang lldb`. The setting `water.lldbDap` takes a path, if yours has an unusual name.

The program stops where it panics, or where a test fails, and says why at that line. A restart builds the program again. For arguments, or to attach to a program that runs, add a `launch.json`:

```json
{
  "version": "0.2.0",
  "configurations": [
    { "type": "water", "request": "launch", "name": "Import", "program": "${workspaceFolder}/main.water", "args": ["data.csv"] },
    { "type": "water", "request": "attach", "name": "Attach", "pid": "${command:pickProcess}" }
  ]
}
```

* A program that reads what you type needs `"runInTerminal": true`.
* To attach, build with `water build --debug`. Other programs have no lines and no variables.
* Ubuntu lets a debugger attach only to programs that it started itself. `sudo sysctl kernel.yama.ptrace_scope=0` changes that until the next start.
* Conditions of breakpoints and the debug console read C expressions, not Water.

## Safety

Checking a program runs its macros, in a sandbox that is still new ([SECURITY.md](../../SECURITY.md)). So the extension starts the compiler only in folders
that you trust. In others there is only highlighting.

## Other editors

Any editor with support for language servers can run `water lsp`, which speaks over standard input and output. The request `water/expandMacro` takes
`{ textDocument, position }` and answers `{ name, expansion }`, or `null` where no macro is called.

## Tests

`npm test` checks the colors, then starts a real VS Code with an empty profile. `WATER_BIN` names the compiler. Without a screen, use
`xvfb-run -a npm test`. The compiler's own answers are tested in `tests/editor`.
