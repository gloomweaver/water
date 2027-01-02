# Water IR

The compiler turns a program into this language, and every backend reads it. A backend only translates: whatever an operation means is
fixed here, so a program behaves the same with each of them. `water ir file.water` prints it, `compiler/ir.water` and `backend/cranelift/src/water.rs` read and check it.

It looks like the input of [QBE](https://c9x.me/compile/), the first backend, but it is smaller, and it does not leave results to the processor.

```
c #include <stdint.h>
data $hello = { b "hello\000" }
data $text = align 8 { l $hello, l 5, l 0 }
function l $twice_or_less(l %x) {
@start
	%s =l alloc8 8
	%big =w csgtl %x, 100
	jnz %big, @less, @twice
@less
	ret %x
@twice
	%y =l mul %x, 2
	ret %y
}
```

## Text

One item per line. Spaces and tabs separate words. `$name` is a function or data, `%name` a register and `@name` a block. Names consist of
letters, digits, `_` and `.`. There are no comments. The order of functions and data has no meaning, and names may be used before they appear.

A number is a decimal integer from -2^63 to 2^64 - 1 and stands for its lowest bits. **Where a floating point value belongs, the number is
its IEEE 754 bits**: `%x =d copy 4607182418800017408` is 1.0. So no backend has to read or round decimal fractions.

## Classes

| Class | Value |
|---|---|
| `w` | 32 bits |
| `l` | 64 bits, also addresses |
| `s` | 32-bit float |
| `d` | 64-bit float |
| `v` | 128 bits, as described under "Vectors" |
| `y` | 256 bits, only for LLVM on x86-64, in functions whose name ends in `_wide` |

Integers have no sign; the operation decides. A register gets its value in exactly one place, and that place comes before every use on
every way through the function. An operand of class `w` may also be an `l` register, which gives its lower half. All other classes must match.

## Functions

`function RESULT $name(CLASS %p SIZE, ...) {`, with `export` in front if C calls it. The result is a class, or nothing. A parameter that is an
address can have a size: as long as the function runs, that many bytes can be read there. Only single values are passed. The compiler passes structs, strings and lists as addresses, and results of that kind through the address in the first parameter,
or the second one after an environment.

A call by address passes the environment of the function first, always as an ordinary `l`. A named function that is used as a value gets a
second version that ignores it. So a call always has exactly the parameters of the function that it reaches.

A name that the module does not define belongs to C: the runtime (`rt_...`), or a C library. Such a call follows the C calling convention
of the platform and has at most 6 arguments. Integers smaller than 32 bits are extended by
the caller; a result smaller than 32 bits has unknown upper bits. Everything else about C is left to the C compiler: structs by value, more arguments, and variable
arguments go through small C functions in lines that start with `c `. They read the arguments from an array of 8-byte cells. All these
lines together are one C file, which is compiled and linked with the program.

A body is a list of blocks. The first one is `@start`, and nothing jumps to it. A block ends with one of

- `ret` or `ret VALUE`
- `jmp @a`
- `jnz W, @a, @b`: `@a` unless the `w` is zero
- `hlt`: the program never gets here. It stops if it does.

A block without one of them continues with the next.

## Operations

`%r =CLASS op a, b` sets a register. `l` and `w` work for all of these, `s` and `d` where it says so.

| Operation | Meaning |
|---|---|
| `add` `sub` `mul` `neg` | Integers wrap around. Also floats, rounded to nearest. |
| `saddo` `ssubo` `smulo` | A `w` from two `l`: 1 if the exact result of `add`, `sub` or `mul` is not a signed `l`, otherwise 0. The operation itself stands right behind, so a backend can do both at once. |
| `uaddo` `usubo` `umulo` | The same for unsigned numbers. |
| `div` `rem` | Signed, rounded toward zero. **Undefined** for a divisor of zero, and for the smallest number divided by -1. The compiler checks for both before. `div` also divides floats. |
| `udiv` `urem` | Unsigned. Undefined for a divisor of zero. |
| `and` `or` `xor` | Bits. |
| `shl` `shr` `sar` | The count is a `w`, and only its lowest 6 bits matter for an `l`, or 5 for a `w`. `sar` repeats the sign. |
| `ceqX` `cneX` | 1 or 0. `X` is the class of the operands. |
| `csltX` `csleX` `csgtX` `csgeX` | Signed, `X` is `w` or `l`. |
| `cultX` `culeX` `cugtX` `cugeX` | Unsigned. |
| `cltX` `cleX` `cgtX` `cgeX` | Floats, `X` is `s` or `d`. With a NaN these and `ceq` give 0, and `cne` gives 1. |
| `copy` | The value. |
| `extsb` `extub` `extsh` `extuh` | From the lowest 8 or 16 bits of a `w`. |
| `extsw` `extuw` | From a `w` to an `l`. |
| `exts` `truncd` | From `s` to `d`, and back, rounded to nearest. |
| `sltof` `ultof` | From a signed or unsigned `l` to a float, rounded to nearest. |
| `stosi` `stoui` `dtosi` `dtoui` | From a float to a signed or unsigned `l`, rounded toward zero. A number that does not fit gives the nearest one that does, and a NaN gives 0. |


## Memory

- `%p =l alloc8 N`: `N` bytes on the stack, aligned to 8, until the function returns. Only in `@start`. The content is unknown.
- `begin %p`, `end %p`: the function uses the bytes at `%p`, which `alloc8` gave, only between these two, and they are unknown again after `begin`. The code between
  them stands in one piece. Another `end` may follow for code that jumps over the first one. A backend can give the same bytes to several of them, or ignore this.
- `loadsb` `loadub` `loadsh` `loaduh` `loadsw` `loaduw` `loadl` `loads` `loadd`: the smaller ones extend to the class of the result.
- `loadn`: like `loadl`, for a length. It is from 0 to 2^47 - 1, and a backend can use that.
- `storeb` `storeh` `storew` `storel` `stores` `stored` `VALUE, ADDRESS`: the smaller ones store the lowest bits.
- `blit FROM, TO, N`: copies `N` bytes. The two are the same or do not overlap.

Bytes are in little-endian order. The compiler writes every offset as a number, so a backend knows nothing about the layout of Water's types. Addresses of
values are multiples of their size, up to 8, except behind pointers that came from C.

`data $name = align N { ... }` is static memory that never changes. Without `align` it can start anywhere. Its parts are `b "text"`, `b N` for one byte, `l N`, `l $name`,
and `z N` for `N` zero bytes. In a text, `\` and three octal digits stand for one byte, and `"`, `\` and everything outside the printable
ASCII characters is written so.

## Debug information

`water build --debug` adds lines that start with `dbg`. They say nothing about what the program does, and a backend may skip them. Only LLVM
uses them. At the top of the module, with a number for each thing of a kind:

* `dbg N file "PATH", "FOLDER"`
* `dbg N fun "NAME", FILE, LINE` is a function as the source has it.
* `dbg N var "NAME", TYPE, ARG` is a variable. `ARG` counts parameters from 1, and is 0 for other variables.
* `dbg N type "NAME", SIZE, FORM...` is a type. The form is one of `int`, `uint`, `float`, `bool`, `char` and `address`, or `pointer`, `array`,
  `struct` or `union` with the parts, which have their places and types. An `address` can say what type is there.

In functions:

* `dbgfun N` comes first, and says which function this is. Functions without it are the compiler's own, and a debugger steps over them.
* `dbgloc FILE, LINE, COL` is the place in the source for what follows.
* `dbgvar ADDRESS, N` says that a variable lives at an address from here on.
* `dbgopen` and `dbgclose` are around code with variables of its own.

## Bits

`ctz`, `clz` and `popcnt` count the zeros at the low end of an `l`, the zeros at its high end, and its ones. For 0 the first two give 64.

## Floats

`sqrt`, `floor`, `ceil`, `trunc` and `abs` take an `s` or a `d` and give the same class.

## Vectors

A `v` holds 16 lanes of 8 bits, 8 of 16, 4 of 32 or 2 of 64, and the operation says which: `.b`, `.h`, `.w`, `.l`,
or `.s` and `.d` for floats. Lane 0 is at the lowest address. Each lane follows the rules above on its own, so integers wrap around.

- `%v =v splat.b W`: the same value in each lane. The operand has class `w` for `.b`, `.h` and `.w`, and only its lowest bits count.
- `%v =v loadv ADDRESS`, `storev V, ADDRESS`: 16 bytes at any address.
- `vadd` `vsub` `vmul` with any lanes, `vdiv` with floats.
- `vsqrt` `vfloor` `vceil` `vtrunc` `vabs` with floats, each with one operand.
- `vand` `vor` `vxor` `vnot`: all 128 bits, without lanes.
- `vceq` with any lanes, `vcslt` and `vcult` with integers, `vclt` and `vcle` with floats: a lane gets all ones for true, and zeros for false.
- `vshr` and `vsar` with integers, as in `%v =v vshr.b V, W`: every lane shifted by the same count, of which only the bits that fit the lane matter.
  `vsar` repeats the sign.
- `%v =v vat TABLE, V`: for each lane of 8 bits in `V` the byte of `TABLE` at that place. Only the lowest 4 bits of a place count.
- `%m =w vbits.b V`: the highest bit of each lane, with lane 0 in bit 0. For `.b`, `.h`, `.w` and `.l`.
- `%n =l vsum.b V`: the sum of all lanes, as numbers without a sign. For `.b`, `.h`, `.w` and `.l`.
- `%m =w vany V`: 1 if any bit is set, otherwise 0.

A `y` has twice as many lanes, and the same operations. `vat` looks up each 16 bytes in the half of the table next to them. `%y =y vrep V` has a `v` in both
halves.

A `v` or `y` never crosses a call; the compiler passes its address instead. QBE has no vectors, so its programs call functions of the runtime for them, with the same results.
