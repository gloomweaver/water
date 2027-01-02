# Proposal: operators for your own types

Not built and not decided. All "before" lines come from a game written in Water, where almost 400 calls of `plus`, `minus` and `times` are in about 190 lines.

## The shape

A struct says what an operator means with a function that has the operator as its name:

```water
struct Vec:
  x: F64
  y: F64
  z: F64

  fn +(self, b: Vec) -> Vec:
    Vec(x: self.x + b.x, y: self.y + b.y, z: self.z + b.z)
  fn -(self, b: Vec) -> Vec:
    Vec(x: self.x - b.x, y: self.y - b.y, z: self.z - b.z)
  fn *(self, k: F64) -> Vec:
    Vec(x: self.x * k, y: self.y * k, z: self.z * k)
  fn -(self) -> Vec:
    self * -1.0
```

`a + b` is then a call of that function with `a` as `self`. Nothing else is new: no keyword, no `impl`, no import.

Before and after:

```water
self.plus(b.minus(self).times(part))
self + (b - self) * part

r.speed = r.speed.plus(wish.times(STEER * dt))
r.speed += wish * (STEER * dt)

let front = ahead.times(vec.cos(bend)).minus(vec.UP.times(vec.sin(bend)))
let front = ahead * vec.cos(bend) - vec.UP * vec.sin(bend)

let goal = seal.at.plus(seal.out.times(22.0)).plus(vec.UP.times(10.0))
let goal = seal.at + seal.out * 22.0 + vec.UP * 10.0
```

## Rules

* **Which:** `+`, `-`, `*`, `/` and `-` in front of a value. They bind as they do for numbers.
* **Where:** in a `struct`, also one with type parameters. Types made with `new` keep the operators that they have.
* **One meaning each:** a struct has one `fn *`, as it has one function of any name. `Vec` times `F64` is `*`, and the other products stay `a.dot(b)` and `a.cross(b)`.
* **The right side** can be another type, and so can the result. A plain number takes the type that the function asks for: `v * 2` works.
* **A number in front:** `2.0 * v` means `v * 2.0`, as it does for `Duration` and `new` types. It works only for `*`. `1.0 / v` is an error.
* **`+=`, `-=`, `*=`, `/=`** follow from the operator. Nobody writes them.
* **`==`** stays as it is: it compares all fields. **`<`** stays an error, because vectors have no order. `sort_by` is there for the rest.
* **Only values:** an operator takes no capability, calls nothing that needs one, and changes neither side. So `a + b` never touches the outside.
* **Overflow:** inside the function, the usual rules hold. A `Money` with an `Int` stops the program when it gets too large. `+%` and the others that wrap are only for numbers.
* **Generic code** needs nothing. `s += x` in `fn total<T>` works for every `T` that has a `+`, as it does for numbers today.

## Mistakes

The messages as they should be. The prototype has shorter ones for some.

| Code | Message |
| --- | --- |
| `v + 1.0` | ``E100: `+` of `Vec` takes a `Vec`, not `F64` `` |
| `v * v` | ``E100: `*` of `Vec` takes an `F64`, not `Vec` `` |
| `1.0 / v` | ``E100: `/` does not work on `F64` and `Vec` `` |
| `p + p` without `fn +` | ``E100: `+` does not work on `Plain`; it has no `fn +` `` |
| `fn +(self, b: Vec, c: cap Clock)` | ``G007: `+` takes `self` and one more value, and no capability`` |
| `fn +` calls a function that needs `Clock` | ``E108: `+` cannot use `Clock`; make it a function with a name``, with the calls that lead there |
| `fn %(self, b: Vec)` | ``G007: only `+`, `-`, `*` and `/` can be functions of a struct`` |

## Other ways

* **A vector type in `std`** with operators built into the compiler. The language stays smaller, but only this one type gains. Colors, money, matrices and complex numbers would still need `plus`. `std` can have a `Vec` in either case, and with this proposal it is ordinary Water code.
* **Ordinary names, `fn add` for `+`.** `a.add(b)` already has a meaning for `Int`: it gives an error in place of stopping. And nobody who reads `fn add` sees that it is also `+`.
* **`impl Add for Vec`**, as in Rust. In Water, `impl` is for capabilities. This would bring in traits, for which nothing else asks.
* **`type Vec = new Simd<F64, 4>`**, if `new` passed on the operators of `Simd`. It is fast, but `v.x` is gone, and it only helps types whose parts are all the same.

## What a prototype showed

A small one (75 new lines in the parser and the code generator) ran the whole game with operators:

* The tests of the game pass, and a round of 6,000 steps ends in the same state, to the last digit.
* The program does the same work: `a + (b - a) * k` makes the same three calls as before, and one copy less. The release build has the same size, give or take 16 bytes of 134 KB.
* `water check` takes as long as before, about 60 ms for the game.
* Lines over 140 characters went from 38 to 28.
* The tests for error messages, grammar and programs pass on Linux x86-64, without QBE. Five checks of the lockdown on old systems fail there, with and without the prototype.

## Cost

About 300 lines, half of them tests and docs:

| Where | What | Lines |
| --- | --- | --- |
| `parser.water` | `fn` with an operator, and its errors | 20 |
| `gen.water`, `emit.water` | the call, `+=`, `-v`, `2.0 * v`, messages | 90 |
| `fmt.water` | `fn +(self` without a space, which it adds today | 5 |
| `lsp.water`, `look.water` | hover and "go to definition" on the operator | 30 |
| `tests/`, `docs/syntax.md` | | 150 |

Risks:

* **Capabilities through other functions.** Functions in between don't list what they need, so the prototype let `fn +` call something that sleeps. The check for that is not in it, and it is the one part that has to be right.
* **Code that looks for calls by name,** such as `water test --changed` and `water lint`, has to know that `a + b` is one. I have not tried either.
* **A `+` that does something odd.** The rules keep it from the outside, but not from being slow or wrong. Only review helps there.

## To decide

1. Is `fn +(self, b: Vec)` the right look?
2. Should `2.0 * v` work by itself? I say yes, because `2.0 * m` already does for `new` types.
3. Should there be a `<` of one's own later, for `sort()`? I would wait until something needs it.
