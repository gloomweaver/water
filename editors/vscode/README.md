# Water for VS Code

Everything except the colors comes from the compiler itself, which the extension starts as `water lsp`.

* Errors and warnings while you type, with repairs for some of them
* Go to definition, also into the standard library; references and rename
* The type of every variable that does not say it, and the capabilities that a call gets by itself: `total(items, log)`
* `copy` behind each value that is [copied](../../docs/details.md#copies) although nobody wrote `.copy()`, with the reason. The setting `water.hints.copies` switches this off
* Hover, completion, the parameters of a call with their explanation, the outline. All but the outline also work for the names of C headers
* Proofs of `std.proof` run while you edit, after a short pause and only if their code has changed. Each says above it whether it holds, and so does the function that it is about, with a
  way to it. A wrong one is an error with values for which it fails. The setting `water.proofs.background` switches this off
* What a macro stands for: "Water: Expand Macro" shows the code of the call at the cursor beside it, and hovering over the call shows the start
* "Water: Switch Handrails Off" for code that uses capabilities [without declaring them](../../docs/permissions.md#--no-handrails-without-declaring-anything). It counts for this folder on this computer, for errors, completion, Run, Debug and
  Profile. The status bar shows it, and a click there switches them back on
* `water fmt` as the formatter, with the settings of `fmt:` in `project.water`, and new lines indented to match
* Debugging: breakpoints with conditions in Water, steps, values, expressions, and the capabilities of a function
* Syntax highlighting

## Install

1. [Install Water](../../README.md#install), 0.6.0 or newer.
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
* The condition of a breakpoint is an expression of Water, such as `name == "bob" and items.len() > 3`. So is what you type under Watch or into the debug
  console, or select and hover over: `users.filter(u => u.age > 30).map(u => u.name)`. A log message takes them in braces: `{items.len()} left`.
* An expression can call the program's functions, but it has no capabilities and cannot change a variable. It runs outside of the program, on a copy of
  what it reads. If a condition cannot be decided, because of a mistake in it or a panic, the program stops there and says why.
* The debug console completes names, fields, methods and functions. For the condition of a breakpoint, VS Code only allows suggestions for the start, such as
  `user.items.len`, and for a log message after a brace. Watch has none.
* A condition in a hot loop is slow, because the program stops for it each time: 20,000 rounds take about 7 seconds.
* "Capabilities" in the Variables view lists what a function may do: where each capability comes from, and its limits.
* In the debug console, a line that starts with a backtick is a command for LLDB.

## Where the time goes

"Profile" above `fn main` runs the program in the terminal. When it ends, or when you stop it with Ctrl+C, the time of each line stands behind it, together
with that of the functions it calls. Bold lines take at least a tenth of the time themselves. The status bar shows the total, and a click there hides it all.
It needs `clang`, and on Linux `llvm-symbolizer`, which Ubuntu and Debian have in the package `llvm`.

## Safety

Checking a program runs its macros, in a sandbox that is still new ([SECURITY.md](../../SECURITY.md)). So in a folder that you do
not trust, the extension starts it with `--no-macros`. Then it starts no other program: macros that compute do not run, and the C compiler reads no
headers. Files that need neither show all errors, and formatting and definitions work. The others show errors in the syntax, and a note says what did not
run. There is no "Run", "Debug" and "Profile", and the folder's settings cannot say which compiler or debugger to use. Compilers up to 0.3.0 do not know
`--no-macros`, so with them there is only highlighting.

## Other editors

Any editor with support for language servers can run `water lsp`, which speaks over standard input and output. For projects that you do not trust,
use `water lsp --no-macros`. The request `water/expandMacro` takes
`{ textDocument, position }` and answers `{ name, expansion }`, or `null` where no macro is called.

## Tests

`npm test` checks the colors, then starts a real VS Code with an empty profile. `WATER_BIN` names the compiler. Without a screen, use
`xvfb-run -a npm test`. The compiler's own answers are tested in `tests/editor`.
