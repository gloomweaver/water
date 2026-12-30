# Changes

Versions are `0.MINOR.PATCH`. A new minor version may break programs, and its entry says how. A new patch version only
fixes things.

## Unreleased

* `water lsp`, a language server, and an extension for VS Code in `editors/vscode`.
* `water lint` reports every error of a file, and warnings.

## 0.1.0

The first release.

* The language of [docs/syntax.md](docs/syntax.md).
* A compiler written in Water, which compiles itself to the same bytes. It makes machine code with Cranelift, LLVM or QBE.
* A library with lists, maps, text, files, JSON, TCP, UDP, HTTP/1.1, command lines and property tests.
* `water run`, `build`, `check`, `test`, `fmt`, `ir` and `--version`.
