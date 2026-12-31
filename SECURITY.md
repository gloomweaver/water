# Security

**Nothing in Water has been audited.** No outside person has reviewed the compiler, the runtime or the library. Do not use
Water 0.1 where a mistake in it would hurt someone.

This page says what Water tries to protect, how well each part has been tested, and what it does not protect at all.

## What is tested, and what is experimental

"Tested" means that the test suite and random testing cover it, with a checker for memory errors where that applies. It does
not mean that somebody tried to break it.

| Part | State |
| --- | --- |
| Reader and grammar | Tested. A second implementation, `tests/syntax/check.water`, agrees with it on damaged inputs. |
| Memory: arenas, freeing, moves, bounds checks | Tested with generated programs under AddressSanitizer. |
| Capability checks | Tested with cases that must be rejected. The rules are not proven. |
| Tasks, channels and locks | Experimental. Checked with ThreadSanitizer on the test programs only. |
| `std.json`, `std.cli`, `std.io`, `std.mem`, `cap Fs` | Experimental. Tested with fixed cases. |
| `cap Net`, `std.http`, `std.web` | Experimental. Tested with fixed cases, broken messages and random damage. Do not put a server on the open internet. |
| Macros and `comptime` | Experimental, in a sandbox of the operating system. See below. |
| `eval` | Experimental. Tested with hostile code, in a process that can reach nothing. The compiler itself reads that code. |
| C interop | Experimental, and unsafe by nature. See below. |

## What Water protects

- **Memory:** Code without `cap Ffi.Unsafe` cannot read or write outside its own values, use freed memory, or use a value from an
  arena after the arena ended. Indexes are checked at run time, also with `--release`. A bug in the compiler can break this.
- **Side effects:** A function can only use files, the network, the environment, the clock or C code if it receives the capability.
  Nothing in the library goes around this. A module that you import cannot do any of it with functions that you do not hand
  a capability. The limits are in the next section.

## What Water does not protect

- **Building runs code.** Macros that compute and `comptime` run as separate native processes, also for `water check`, `water lint` and
  `water lsp`, so opening a file in an editor can run its macros. The language gives them only what `macros:` in `project.water` lists, the
  operating system holds them to that, and a time limit stops them. They get a few harmless variables of your environment, such as `PATH`, and no
  tokens. On macOS, a program that a macro starts can still ask the system for the environment of your other programs. All of this is young. `project.water` belongs to the project, so
  look at its `macros:` before you build something that you do not trust, or use a container or a virtual machine. In a folder that you
  do not trust, the VS Code extension uses `water lsp --no-macros`, which starts no other program. `water fmt` only runs the functions that `@fmt(with: ...)` names, in the same sandbox as macros and without capabilities. The C compiler, which reads headers and links programs, is not in a sandbox.
- **`cap Ffi.Unsafe` is everything that the program has.** C code can read and write all memory, so it can use each capability that `main`
  takes. The operating system holds the program to those (Landlock and seccomp on Linux, the sandbox on macOS), but only to single files, whole folders and
  ports. [docs/permissions.md](docs/permissions.md) says what else it does not see. Water checks the types of a call against the C header,
  but not lengths, lifetimes, or whether the library may be called from several threads.
- **`cap Ffi.Sandbox` runs C code in a process of its own,** without files, network, other processes and the data of the program. What comes back is checked to be
  a value of its type, but the C code decides which one. A mistake in the kernel could let it out, and it can measure time.
- **`cap Fs` is all files.** `fs.limit(read: "data/**")` and `cap Fs.limit(...)` in a type limit it, and links cannot lead out. The
  limits are checks inside the program, so they hold for Water code and not for C code.
- **UDP senders can be forged.** The address in a `Packet` proves nothing, so an answer may go to someone who never asked.
- **`cap Net` is the whole network,** including services that only this computer can reach. Check addresses that come from
  outside before you connect to them.
- **HTTP servers.** Limits hold for each wait and each message, not for a whole request, so slow clients can occupy all tasks.
  A panic in a handler ends the whole server. Put a tested server in front.
- **Resource use.** Nothing limits memory, threads or time. Every `scope.spawn` starts a thread. Deep recursion ends the
  program with a segmentation fault. A task that waits forever keeps its scope waiting forever.
- **Integer overflow** stops the program, so nobody gets a wrong size, but a number from outside can end the program this way. Use `a.add(b)` and
  its like where that matters. Only `+%`, `-%`, `*%`, `U8.wrap(x)`, `AtomicInt` and `Simd` wrap around.
- **Secrets.** Freed memory is not cleared, and comparing strings takes longer the more of them is equal. Do not compare
  passwords or keys with `==`.

## Cryptography and TLS

Water has none of its own. `net.connect_tls`, and `std.http` for `https:` addresses, use what the system has: OpenSSL 3 or 4 on Linux, and
the Network framework on macOS. So updates of the system also reach programs that are built already.

- The other side has to prove its name with a certificate that the system trusts, and TLS 1.2 is the oldest version that is accepted. There is no
  way to turn that off.
- Whoever starts a program can name more certificates to trust, with `SSL_CERT_FILE`, and on Linux also `SSL_CERT_DIR`.
- On macOS, nobody notices if an attacker cuts off an answer that does not say how long it is. On Linux that is an error.
- `connect`, `listen` and UDP do not encrypt anything, and neither does the server in `std.http`.
- For anything else, use a C library through `#import`, with the limits of `cap Ffi.Unsafe` above.

## Without the handrails

`--no-handrails` gives every function of a program all capabilities, and the operating system holds it to nothing. A mistake in the program, or code that you pasted
into it, can then do what you can do. Libraries in `libs/` still get only what `project.water` allows, but nothing outside of the language holds them to that.

Code in `water i` gets only the terminal, the clock, random numbers and its arguments, unless `--allow` or `--allow-all` gives it more.

## The compiler's own files

The compiler runs `qbe`, `clang` and `cc` (or `$CC`) from your `PATH`, and `water-cranelift` from its own folder or `$WATER_CRANELIFT`. It keeps compiled macros in `$XDG_CACHE_HOME/water` or
`~/.cache/water` and runs them from there, so nobody else may be able to write to that folder.

## Reporting a problem

There is no private address for reports, and only the latest commit is maintained.
