# C libraries

Import the header, and call its functions.

```water
#import "math.h" as c

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  io.print("{c.sqrt(2.0)} {c.M_PI}")
```

```
1.4142135623730951 3.141592653589793
```

* `#import` finds a header next to the Water file first. That one can add to a library's header of the same name, with `#include <name.h>`: `<` and `>` look in
  the libraries first.
* `#import` has no space after the `#`. Without `as c`, the name is that of the file: `math.sqrt`.
* **`cap Ffi.Unsafe`** is needed for every call into C, because C code can read and change all memory of the program. So a signature shows who uses C. Like
  other capabilities it is passed on by itself. If it is written, it comes last: `c.sqrt(2.0, ffi)`.
* In an editor, `c.` lists what the header has, and hovering over a name shows its types in Water, the declaration in C and the comment of the header.
* Functions, simple constants from `#define`, enums and structs come through. [Below](#what-does-not-work) is what does not.

In a project, `Ffi.Unsafe` has to be in the `caps` of `app`, and in the `caps` of each library that uses C, see [permissions.md](permissions.md#projectwater).

## Libraries

Options for the linker and for headers stand before the file name:

```sh
water run -lsqlite3 main.water
water build -lsqlite3 --release main.water -o notes
```

| Option | Says |
| --- | --- |
| `-lNAME` | link with `libNAME` |
| `-LDIR` | libraries are also in this folder |
| `-IDIR` | headers are also in this folder. The folder of the file with the `#import` is searched anyway |

What the C library itself needs, such as `math.h`, is always linked. `test` takes the same options.

### Libraries of a project

`water fetch` with the address of a library adds it to your project:

```
$ water fetch https://github.com/madler/zlib
zlib: the newest release is v1.4
zlib: downloaded commit 99623ef70973 from github.com
zlib: 15 C files, and they compile
project.water: added

  zlib:
    git: "https://github.com/madler/zlib"
    rev: "99623ef7097352da7993ba614161fd6a311e046e"  # v1.4
    sources: ["*.c"]
    defines: ["HAVE_UNISTD_H"]

Use it with

  #import "zlib.h" as zlib
```

It changes nothing but this entry. If there is no `project.water`, but one file with a `main`, it makes one. [Below](#how-water-fetch-finds-the-c-files) is how it finds the files.

| Command | Adds |
| --- | --- |
| `water fetch https://github.com/madler/zlib` | the newest release, or the newest commit if there are no releases |
| `water fetch https://github.com/madler/zlib v1.3.1` | this release, or a whole commit |
| `water fetch https://example.com/zlib-1.4.tar.gz` | this archive |
| `water fetch raylib` | a library that Water knows, because its settings cannot be guessed: `pcre2`, `raylib` or `sqlite`. Their addresses give the same |
| `water fetch` | nothing. It downloads what `project.water` names, for example on another machine |

You can also write `c_libs:` by hand:

```water
project:
  name: "packer"
  version: "0.1.0"
  main: "main.water"

app:
  caps: [Stdio, Ffi.Unsafe]

c_libs:
  zstd:  # downloaded, and compiled into the program
    url: "https://github.com/facebook/zstd/releases/download/v1.5.7/zstd-1.5.7.tar.gz"
    sha256: "eb33e51f49a15e023950cd7825ca74a4a2b43db8354825ac24fc1b7ee09e6fa3"
    sources: ["lib/common/*.c", "lib/compress/*.c", "lib/decompress/*.c"]
    include: ["lib"]
    defines: ["ZSTD_DISABLE_ASM=1"]
  sqlite:  # installed on the machine
    system: "sqlite3"
    version: "3"
```

```
$ water fetch
zstd: downloaded 2.3 MiB from github.com, the checksum is right
zstd: unpacked 637 files, left out 2 links
sqlite: 3.45.1 is installed
$ water run
```

Each library comes from one place:

| Line | Where from | Goes with |
| --- | --- | --- |
| `url:` | a `.tar.gz` or `.zip` over `https:`. The address can have any ending | `sha256:`. Without it, `water fetch` unpacks nothing and prints the line to add |
| `git:` | a repository over `https:` that everybody can read | `rev:`, a whole commit. Tags and branches can change, so they are errors |
| `path:` | a folder of the project | |
| `system:` | installed on the machine. `pkg-config` finds it, or else the linker | `version:`, if you want: the installed one has to begin with it. `headers:` for [the limit to one library](#only-one-library) |

**A program with a library from `system:` needs it on every machine where it runs,** because only the other three become a part of the program. On macOS it otherwise ends with
`Library not loaded`. So a program for others takes the C files or [a static library](#libraries-that-are-already-compiled), for example with `water fetch raylib`.

The first three are compiled from `sources`. `*` stands for any part of a name, and an entry with `!` leaves out what the others have:
`["src/*.c", "!src/*_test.c"]`. Without `sources`, a library has only headers.

* **`include`** has the folders with headers. Without it, that is the top folder of the library.
* **`copies`** gives files a second name, for libraries that say "first copy this file": `["src/config.h.generic -> src/config.h"]`. Headers and `sources` then
  find the new name as if it were in the library. The library itself stays as it is, and a name that it already has is an error.
* **`defines`** are `NAME` or `NAME=value`, as after `-D`. They count for the C files, and for every header that the program imports. If two libraries define the same
  name, a header gets the value of the library that it belongs to, and a header of your own the last one.
* **`flags`** takes `-O...` (`-O2` without it), `-std=...`, `-fno-...` and features of the processor, such as `-mavx2`. Other flags could load or start something.
* **`link`** names static libraries in it that are already compiled, such as `["lib/libraylib.a"]`, in place of `sources` or next to them. See [below](#libraries-that-are-already-compiled).
* **`needs`** names libraries of the system that this one is linked with, as `-l` does: `["X11"]`. **`frameworks`** does the same for frameworks of macOS, such as
  `["Cocoa"]`, and means nothing on Linux.

#### Lines for one system

What differs between systems stands in a block in the entry. `macos:` and `linux:` are for all processors, and `macos-arm64:`, `macos-x86-64:`, `linux-arm64:` and
`linux-x86-64:` for one:

```water
c_libs:
  raylib:
    git: "https://github.com/raysan5/raylib"
    rev: "02566453880e06bec97f5b8160fa6fe1e98397ca"  # 6.2
    sources: ["src/r*.c"]
    include: ["src", "src/external/glfw/include"]
    defines: ["PLATFORM_DESKTOP_GLFW", "GRAPHICS_API_OPENGL_33"]
    linux:
      defines: ["_GLFW_X11"]
      needs: ["X11"]
    macos:
      sources: ["!src/rglfw.c", "src/rglfw.m"]
      copies: ["src/rglfw.c -> src/rglfw.m"]  # so that it is compiled as Objective-C
      frameworks: ["Cocoa", "IOKit", "CoreVideo", "QuartzCore", "OpenGL"]
```

* Lists are added to those outside of the blocks. Everything else can only stand in one place.
* A block can also say where the library comes from, such as `system:` in `macos:` and `git:` in `linux:`. Then the entry needs no such line outside.
* `sources` in `macos:` takes Objective-C too, in files that end in `.m`.

#### Libraries that are already compiled

Some libraries have archives with a compiled version for each system. `water fetch` with the address of one writes this:

```water
c_libs:
  raylib:
    include: ["include"]
    link: ["lib/libraylib.a"]
    linux-x86-64:
      url: "https://github.com/raysan5/raylib/releases/download/6.2/raylib-6.2_linux_amd64.tar.gz"
      sha256: "586bbc32f3596d439382b1c5dbc6c1c573eb7e1d00fe92be7d4deb116883720d"
      needs: ["X11"]
```

On another system, `water fetch` with the address of the archive for that one adds its block to the entry.

* **Nobody can read what such a library does.** The checksum only makes sure that it stays the same. So take the C files if there are some.
* Only static libraries work, which end in `.a`. With a `.so` or `.dylib`, the finished program would only run where that file is. Use `system:` for those.
* `water fetch` tries a few libraries and frameworks that others often need. If a function is still missing, it says so, and you name the library in `needs` or `frameworks`.

The first build compiles the library and keeps the result, until its lines, its files or the C compiler change. A program that imports no header needs none
of the libraries. A `libs/` library can have `c_libs:` for working on it by itself, but in a project only the project's own file counts. If something is
missing there, the error shows the lines.

Water runs no `configure`, `make` or `cmake`. A library that needs them, such as OpenSSL, has to be installed.

#### How `water fetch` finds the C files

* **A release** is a tag with a version, such as `v1.4` or `pcre2-10.50`. The highest one counts, without betas and release candidates.
* It takes the C files in `src`, `lib` or `source`, or else those in the top folder. Folders for tests, examples, tools and documentation do not count, nor do files with a `main` and files
  that others include.
* Then it compiles them in the same sandbox as a build, adds folders with headers to `include` where one is missing and the definition `HAVE_UNISTD_H` where the library asks for it, and checks that all parts fit together: no function is missing, and none is
  there twice.

This works for libraries that need no settings. If something does not fit, `water fetch` adds nothing, says what is wrong, and prints the start of an entry for you to complete. It tries
the files on your system only. Another one can need other files, see [above](#lines-for-one-system).

#### Downloads

**Only `water fetch` downloads.** It needs `curl`, or `git` for a repository. The files go to `~/.cache/water/c/`, or below `XDG_CACHE_HOME`, in a folder with
the name of the checksum or commit. Projects share it, and the project itself does not change. If you delete it, `water fetch` brings it back.

Nobody has to trust an archive for unpacking and compiling it:

* An archive with another checksum is not unpacked. The limits are 256 MiB for the download, 1 GiB unpacked, and 100,000 entries. What `git` loads
  is only measured afterwards.
* A path that leads out of the folder, a device, a control character in a name, or two names that differ only in capital letters refuse the whole archive.
* Links are left out, and no file can be run.
* `git` checks nothing out, so no hooks, filters or submodules run. It does not see your settings, and so no passwords either.
* The operating system holds the program that unpacks, and the C compiler on `sources`, to the folder of the library and one for the result. They have no
  network. `--no-sandbox` turns this off, for a system that has no such means.
* Headers are read without the sandbox, by every command that checks a program.

**The finished program runs that C code**, with everything that [C code can reach](#what-c-code-can-reach).

#### Only one library

`Ffi.Unsafe.limit(lib: "shape")` allows the functions of that entry in `c_libs`, and no others. It works in `caps`, in signatures, and as
`ffi.limit(lib: "shape")`:

```water
libs:
  drawing:
    caps: [Ffi.Unsafe.limit(lib: "shape")]
```

```water
#import "shape.h" as c

fn area(w: Int, h: Int, ffi: cap Ffi.Unsafe.limit(lib: "shape")) -> Int:
  c.area(w, h)
```

* **It only binds Water code.** The C code of the library can still do everything that [C code can do](#what-c-code-can-reach), and `ffi.store` writes to any
  address.
* The compiler checks each call, so nothing is left to do when the program runs. Such a capability cannot be passed on as a whole `Ffi.Unsafe`.
* **Which functions a library has:** those that its own headers declare. For an installed library these are the files that `headers` names, such as
  `headers: ["curl/*"]`. Without `headers`, it is one file with the name of the library, such as `sqlite3.h` for `system: "sqlite3"`.
* A header of your own next to the Water file does not count, even if it includes that of the library. What it declares needs all of `Ffi.Unsafe`.

### Your own C code

In a project, `path:` compiles it:

```water
c_libs:
  shape:
    path: "shape"
    sources: ["*.c"]
```

Without a project, make a library of it first. With this `shape.h`:

```c
typedef struct { int width, height; } box;
long area(box b);
void grow(box *b, int by);
```

and this `shape.c`:

```c
#include "shape.h"
long area(box b) { return (long)b.width * b.height; }
void grow(box *b, int by) { b->width += by; b->height += by; }
```

a program can be:

```water
#import "shape.h" as c

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  var b = c.box(width: 3, height: 4)
  c.grow(b!, 1)
  io.print("{b} has an area of {c.area(b)}")
```

```sh
cc -c shape.c
ar rcs libshape.a shape.o
water run -L. -lshape main.water
```

```
box(width: 4, height: 5) has an area of 20
```

## Values

| In C | In Water |
| --- | --- |
| integers of up to 32 bits | any integer goes in, and an `Int` comes back. One that does not fit stops the program |
| `long`, `int64_t` | `Int` |
| `size_t`, `uint64_t` | `U64`. `Int(...)` converts it |
| `double`, `float` | `F64`, `F32` |
| `const char *` as a parameter | a `Str`, or `ffi.view(text)`, see [below](#text) |
| any pointer as a result | `CPtr` |
| any pointer as a parameter | a `CPtr`, `None` for null, a `Str`, `x!` for a number or struct, a list or `Array` of numbers |
| a struct | a struct with the same fields: `c.box(width: 3, height: 4)` |
| a function pointer | a function, see [callbacks](#callbacks) |

The fields of a struct are not converted. If they come from an `Int`, write `c.box(width: I32(w), height: I32(h))`. That stops the program if the number does not fit; `I32.wrap(w)` keeps the lowest bits instead.

### Text

A `Str` can be passed as it is. C gets a copy with a zero at the end, which is freed at the end of the block with the call. If C keeps the pointer for
longer, it needs a copy of its own.

For a long text, `ffi.view(text)` in the call gives C the text itself, without a copy:

```water
#import "string.h" as c

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  let text = "one\0two\n"
  let end = c.memchr(ffi.view(text), 10, text.len())
  io.print(str(end.is_null()))
```

```
false
```

* **There is no zero at the end**, so C has to get the length too. A function such as `strlen` would read on behind the text.
* The text can have zero bytes in it. With a copy, they stop the program.
* C must not keep the pointer. It is good only during the call.
* The parameter has to be `const`, and `void *` or a pointer to bytes. `ffi.view(text)` can only stand directly in the call.

Text from C is a `CPtr`. `ffi.text(p)` copies it, and is `None` for null:

```water
#import "stdlib.h" as c

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  io.print(ffi.text(c.getenv("NO_SUCH_NAME")) ?? "not set")
```

```
not set
```

`ffi.bytes(p, n)` copies `n` bytes into a `[U8]`.

### Places that C writes to

A `!` behind a variable gives C its address:

```water
#import "stdlib.h" as c
#import "stdio.h" as out

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  var end = CPtr.null()
  let n = c.strtol("42 fish", end!, 10)
  io.print("{n}, then{ffi.text(end) ?? ""}")

  var buffer = Array<U8, 16>.new(0)
  let len = out.snprintf(buffer!, 16, "%d liters", n)
  io.print(buffer.list()[0..len].text())
```

```
42, then fish
42 liters
```

* The type has to be the one of C: `var e: I32 = 0` for an `int *`.
* Water does not know how much C writes. Too little room is a mistake that nothing finds.

### Memory of C

`ffi.load<T>(p)` reads a value, `ffi.store(p, value)` writes one, and `p.add(bytes)` moves the pointer. `T` is a number, `Bool`, `CPtr` or a struct of these.

```water
#import "stdlib.h" as c

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  let p = c.malloc(16)
  ffi.store(p, 7)
  ffi.store(p.add(8), 2.5)
  io.print("{ffi.load<Int>(p)} {ffi.load<F64>(p.add(8))}")
  c.free(p)
```

```
7 2.5
```

Null stops the program. Every other wrong pointer does what it does in C. What C allocates, C has to free: Water does not know about it.

## Callbacks

A Water function can stand where C wants a pointer to one. Pointers arrive as `CPtr`, and integers of up to 32 bits can be `Int`. It may take `ffi` last.

```water
#import "stdlib.h" as c

fn by_size(a: CPtr, b: CPtr, ffi: cap Ffi.Unsafe) -> Int:
  Int(ffi.load<I32>(a)) - Int(ffi.load<I32>(b))

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  var xs: [I32] = [5, 3, 9, 1]
  c.qsort(xs!, 4, 4, by_size)
  io.print("{xs}")
```

```
[1, 3, 5, 9]
```

* A function literal needs its types here: `fn(a: CPtr, b: CPtr) -> Int:` and a block. The short form `(a, b) => ...` does not work.
* A function that uses variables from outside works only until the C function that got it returns, and only on the same thread. A later call stops the
  program. C can keep a function without such variables.
* A literal that stands directly in the call may use capabilities from outside, such as `io`.
* A panic in a callback ends the program, also inside a `catch`, because the C code below it cannot be left halfway.

If C calls from several threads, or several tasks call C, the C code has to be made for that.

## C functions that wait

Tasks share a few threads, one for each core. A C function that waits, for a disk, a lock or the network, keeps its thread meanwhile. Name such functions in a
block below the import, and another thread runs the other tasks for as long as the call takes:

```water
#import "unistd.h" as c:
  blocking: [usleep]

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  wait()
  io.print("done")

fn wait(ffi: cap Ffi.Unsafe):
  with scope = Scope.default()
  for _ in 0..200:
    scope.spawn c.usleep(100_000)
```

```
done
```

All 200 tasks wait at the same time, so this takes 0.1 seconds.

* **What to name:** functions that may wait for a tenth of a millisecond or longer, such as `sqlite3_step`. A listed call costs a little more than another one, so
  leave out those that only compute for a moment.
* **What happens without it:** nothing breaks. The runtime notices after a few milliseconds that a thread is held up, and moves the other tasks then.
* The list holds for the whole program, also for other files that import the same function.
* The function runs in the thread of its task, so it may call back into Water.
* Each call that waits needs a thread of its own. If thousands of tasks may wait in C at once, limit them, for example with a channel.
* It makes no difference in tasks that `sched.scope` runs.

## What C code can reach

The operating system holds the whole program to the capabilities of `main`, C code included. This program does not take `Fs`, so C cannot open the file either:

```water
#import "stdio.h" as c

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  let file = c.fopen("/etc/hostname", "r")
  io.print("opened: {not file.is_null()}")
```

```
opened: false
```

With `fs: cap Fs.limit(read: "/etc/hostname")` in `main`, it can. `main` does not have to use `fs` for that. A program that keeps an SQLite file needs
`Fs` with `read` and `write` for it.

* The system opens **folders**, not files. So C could read all of `/etc` in this example, and only Water code is held to the one file.
* A window on Linux needs the socket of the display and the file with its key, so `Net` and `Fs` for that file, or `--no-lockdown`.
* Of `Net`, only the port binds C code, and not the name of the host. `Env`, `Clock`, `Rand` and `Stdio` do not bind it at all.
* C code can do anything to the memory of the program, so it can also change what Water code does. The system still holds it.
* `water build --no-lockdown` turns this off.

[permissions.md](permissions.md#the-lockdown-of-the-finished-program) has the whole list.

## C code in a sandbox

`Ffi.Sandbox` runs C code in a process of its own. A mistake in it cannot touch the memory of the program, and a crash there is only an error here:

```water
#import "stdlib.h" as c

fn main(io: cap Stdio, ffi: cap Ffi.Sandbox):
  io.print("{ffi.run("42 apples", number)}")
  io.print("{ffi.run("42 apples", broken)}")

# These two run in the other process, so they have `Ffi.Unsafe`.
fn number(text: Str, ffi: cap Ffi.Unsafe) -> Int:
  Int(c.atoi(text))
fn broken(text: Str, ffi: cap Ffi.Unsafe) -> Int:
  c.abort()
  0
```

```
42
SandboxError.Crashed(msg: "stopped by signal 6 (Aborted)")
```

* **`ffi.run(value, function, memory: 64.mb, time: 1.s)`** copies the value into the process, calls the function there and copies the result back. Without them, the limits are the ones
  that stand here.
* **The function** takes the value and `Ffi.Unsafe`. It cannot use variables from around it, so all that it knows is in the value. For several values, use a struct.
* **What it can reach:** no files, no network, no other processes, and nothing of the program: no values, arguments or environment. What C prints goes nowhere, and it cannot start threads.
* **The result** is that of the function, or a `SandboxError`: `OutOfMemory`, `TimedOut`, `Crashed` with a message, or `NoSandbox` if the system has none. Then nothing ran.
* **`OutOfMemory`** comes from Water code. On Linux, C code gets no more memory from `malloc` and decides itself what to do. On macOS, the process ends when it uses more than
  allowed, which can take a few milliseconds to notice.
* **Each run starts fresh,** so C keeps nothing from one call to the next. A run costs about 0.2 ms on Linux and 0.3 ms on macOS, and more for large values. Give it a whole job, such as decoding a picture, and not each call of C.
* As many runs as the computer has cores go at the same time, and the others wait. The other tasks go on meanwhile.
* Pointers, channels, locks, functions and capabilities cannot be copied to another process.
* `Ffi.Sandbox.limit(lib: "shape")` allows only one library, and then the function takes `Ffi.Unsafe.limit(lib: "shape")`.
* `main` needs no `Ffi.Unsafe` for this, and in `project.water`, `caps` has `Ffi.Sandbox`. `--no-lockdown` does not turn this sandbox off.
* On macOS, a program that already runs inside of another sandbox gets `NoSandbox`.

## Tests

No stand-in can take the place of `Ffi.Unsafe`. So a test that calls C is a [live test](tests.md#live-tests), and runs with `water test --live -L. -lshape main.water`:

```water
#import "shape.h" as c

test "area" (ffi: cap Ffi.Unsafe):
  assert c.area(c.box(width: 3, height: 4)) == 12
```

To test the code around a library without it, declare a capability of your own with the few functions that you need. One struct implements it with C, and a
test [binds another one](tests.md#your-own):

```water
#import "shape.h" as c

cap Shapes:
  fn area(width: Int, height: Int) -> Int

struct CShapes:
  private ffi: cap Ffi.Unsafe

  fn new(ffi: cap Ffi.Unsafe) -> CShapes:
    CShapes(ffi: ffi)

impl Shapes for CShapes:
  fn area(self, width: Int, height: Int) -> Int:
    c.area(c.box(width: I32(width), height: I32(height)), self.ffi)

fn cost(width: Int, height: Int, shapes: cap Shapes) -> Int:
  shapes.area(width, height) * 5

fn main(io: cap Stdio, ffi: cap Ffi.Unsafe):
  let shapes = CShapes.new(ffi)
  io.print("{cost(3, 4, shapes)}")

test "five for each":
  with shapes = Shapes:
    fn area(width, height):
      10
  assert cost(1, 1) == 50
```

`cost` knows nothing of C, and its test needs no `--live`. The file still imports the header, so the `-L` and `-l` of the library are needed here too.

## What does not work

* Variables of C, such as `stdout` and `errno`. `c.fflush(None)` writes out everything that C has collected.
* Macros with parameters
* `long double`, and structs with arrays, bit fields, unions or packing
* Using a C function as a value: `let f = c.abs`. Write a function around it.

The rest of the header can still be used. A function that needs one of these types is only an error when it is called.

## Common errors

| Message | Reason |
| --- | --- |
| `` `sqrt` needs `cap Ffi.Unsafe`, and nothing here gives it `` | add `ffi: cap Ffi.Unsafe` to the function, and to those that call it |
| `` cannot read C header: there is no `x.h` `` | the library is not in `c_libs:`, its headers are not installed (`libsqlite3-dev` on Ubuntu), or `-I` is missing. An editor does not know `-I` |
| `` no library has the C function `shape_area` `` | `-l` is missing, or the library has no such function |
| `` `zstd` is not downloaded; run `water fetch` `` | the project is new on this machine, or the cache was deleted |
| `` there is no C library `sqlite3` where the linker looks `` | the library is not installed, or `-L` is missing |
| `this C function may change the list; pass a variable with !` | the parameter is not `const` in C |
| `expected Int, found U64` | a `size_t`: write `Int(c.strlen(s))` |
| `... does not fit in this C parameter` | a number that is too large for a C `int`, while the program runs |
| C finds no file, although it is there | `main` does not take `Fs`, or its limit is too narrow |

[examples/sqlite.water](../examples/sqlite.water) is a whole program with a C library.
