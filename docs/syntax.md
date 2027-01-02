# Water Syntax Specification

The tests in `tests/syntax/` are part of this specification. Where the prose and a test disagree, one of them has a bug.

Water has two syntax layers:

1. **The reader** turns text into a tree of four node kinds. It knows no keywords.
2. **The core grammar** gives meaning to those trees: `fn`, `let`, `match`, `cap`, and so on.

Macros run between the two. They take reader trees and return reader trees.
`[choice]` marks decisions that could have gone another way. Section 4 collects them.

---

## 1. The Reader

### 1.1 Nodes

| Node | Contents | Written in tests as |
| --- | --- | --- |
| **Atom** | One identifier, literal, operator, or directive | its source text |
| **Group** | One or more nodes; a `Block` may only come last | `(group n ...)` |
| **Brackets** | Zero or more `Group`s, plus delimiter kind | `(parens g ...)`, `(brackets g ...)`, `(braces g ...)`, `(angles g ...)`, `(text g ...)` |
| **Block** | One or more `Group`s | `(block g ...)` |

A file is a sequence of `Group`s, written `(top g ...)`.
Every node carries its source position. Comments, blank lines, and spacing are not in the tree.

### 1.2 Source Text

* Source is UTF-8. NUL (`\0`) and a UTF-8 BOM are errors (`R001`).
* Lines end in LF or CRLF. A bare CR is an error (`R001`).
* Indentation uses spaces only. A tab in the leading indentation of a line containing a token is an error (`R002`). Any other tab is plain whitespace.
* Outside strings, character literals, and comments, only printable ASCII (plus whitespace) is allowed (`R001`).

### 1.3 Comments and Directives

`#` starts a comment running to the end of the line, unless the immediately following character is an ASCII letter or `_`. In that case `#name` is a single directive atom, as in `#import "sqlite3.h"`. `[choice]`

Comments therefore require a space or punctuation after `#` (`# like this`, `#!`, `##`, `#---`, or `#` at end of line). A mistaken `#like this` is never silently dropped; it reaches the core grammar, which rejects unknown directives.

### 1.4 Atoms

* **Identifiers:** `[A-Za-z_][A-Za-z0-9_]*`. The reader treats all identifiers identically.
* **Integers:** Decimal, `0x`, `0o`, or `0b`. `_` may separate digits, but may not appear first, last, twice in a row, or immediately after a base prefix. A multi-digit decimal integer may not start with `0` (`0` is valid; `00` and `01` are `R005`).
* **Floats:** Require a digit on both sides of `.` (`1.5`, `1e9`, `2.5e-3`). `1..5` is a range and `1.max` is a member access.
* **Malformed numbers:** A number touching a letter or containing invalid digits is `R005` (`12ab`, `0x`, `0b12`, `1__0`, `1e`). There are no signed literals; `-1` is two atoms.
* **Strings:** `"..."` on a single line, possibly with holes (1.7). Escapes: `\n`, `\r`, `\t`, `\0`, `\\`, `\"`, `\'`, `\xNN` (`00`–`7F`), and `\u{...}` (1–6 hex digits, valid Unicode scalar value). Invalid escape is `R004`; reaching end of line is `R003`. `"""` is reserved (`R015`).
* **Characters:** `'a'` with the same escapes and no holes (`'{'` is a brace); must hold exactly one Unicode scalar value (`R014` otherwise).
* **Operators:** Fixed table, longest match (except `>` inside angle brackets; see 1.5):
```text
<<=  >>=  ..=  +%=  -%=  *%=
->   =>   |>   ==   !=   <=   >=   <<   >>   ??   ..   +=   -=   *=   /=   %=   &=   |=   ^=   +%   -%   *%
+    -    *    /    %    =    <    >    !    &    |    ^    ~    .    ?    $    :    @

```


* **Reserved tokens:** `;`, `` ` ``, `\`, and `"""` are errors (`R015`).

### 1.5 Brackets

`( )`, `[ ]`, and `{ }` hold `Group`s separated by commas. One trailing comma is allowed. An empty `Group`, such as `(a,,b)` or `(,)`, is an error (`R012`).

Newlines and indentation inside these brackets are whitespace, except where a `Block` opens (1.6).
An unclosed bracket is reported at its opener (`R009`). A mismatched closer is reported at the closer (`R010`). A comma not directly inside brackets is an error (`R011`), except in `all i in a, j in b: c`: from `all` or `any`, a name and `in` up to the next `:`, a comma is an operator atom of the same `Group`, also inside brackets; and between the names of `with a, b`, at the start of a `Group`.

**Angle brackets `[choice]`:** `<` opens an `(angles ...)` bracket when both hold:

1. It immediately follows an identifier (no whitespace), and
2. It is immediately followed by an ASCII letter, `_`, `(`, `[`, or `$`.

Otherwise `<` is an operator atom. Thus `Map<Str, Int>` and `Array<u8, 16>` are bracket nodes, while `a < b` and `a<3` are comparisons. (Because digits do not trigger `<`, a type-level integer argument cannot be the *first* argument in `<...>`; e.g. `Array<u8, 16>` is valid, whereas `Vec<4>` is not.)

Directly inside angle brackets, `>` always closes one angle bracket—overriding longest-match for `>>` and `>>=`—so `List<List<Int>>` works. Angle brackets must close on the same line they open (`R009` otherwise). `if a<b:` therefore fails with `R009` at `<`, with a diagnostic suggesting spaces around `<`.

### 1.6 Lines, Blocks, and Continuation

The indentation of a `Group` is the column of the first token on the line where that `Group` starts.

* **Lines:** Outside brackets, each line starts a `Group`. All `Group`s in a `Block` start in the same column. Top-level `Group`s start in column 1.
* **Blocks:** A `:` that is the last token on its line opens a `Block`. The next non-blank line must be indented deeper than the `Group` holding the `:` (`R008` otherwise), and establishes the column for that `Block`. A `:` anywhere else is an ordinary operator atom; there are no one-line blocks. The `Block` ends at the first line indented less than its column; that line must align with an enclosing `Block` (`R007` otherwise).
* **Continuation `[choice]`:** A line indented deeper than the preceding `Group`, when no `Block` was opened, continues that `Group` if its first token is an operator atom. Otherwise, and for `@`, it is an error (`R006`). If a continued `Group` ends with `:`, the resulting `Block` only needs to be indented deeper than the `Group`'s starting line:
```water
let total = subtotal
    + tax
    - discount
```


* **Depth `[choice]`:** Code can be nested up to 500 levels (`R017`), so that no input exhausts the stack. A bracket, or a text with holes, takes 3 levels, and a `Block` 5. In a `Group`, each operator atom, `if` and `not` takes 1, because `a + b + c` is `(a + b) + c`; `.`, `?` and brackets only count for the operand that they belong to, and only the deepest operand counts. A `Group` that starts with `else` is one level below the one before it, if that starts with `else` too.
* **Blocks inside brackets:** The same `:` rule applies inside `( )`, `[ ]`, and `{ }`, allowing function literals as arguments. The `Block` ends at a line indented less than its column or at the closing bracket, wherever that stands. After the `Block`, only `,` or the closing bracket may follow (`R013`), and in a hole also an `else` (1.7). A `Block` cannot be empty, so the closing bracket cannot come first (`R008`):
```water
xs.each(fn(x: Int):
  dbg(x)
)
```



### 1.7 Text with Values Inside

`{` in a string opens a **hole**, which holds one expression and ends at its `}`:

```water
"  {dst} = add {left}, {self.name(right)}"
```

* **Escape:** `{{` and `}}` stand for `{` and `}`, everywhere text can have holes. A lone `}`, an empty `{}` and a hole with a comma are errors (`R016`), so a forgotten escape never changes a program silently. `[choice]`
* **Inside a hole** the reader reads ordinary code, so quotes need no escape: `"{names.join(", ")}"`. In a string, a hole and every bracket in it close on the same line (`R009`).
* **Tree:** Text with holes is a `Brackets` node of the kind `text`. Each of its `Group`s holds one string or one `{ }`: `"a {b}"` is `(text (group "a ") (group (braces (group b))))`. A string without holes is an `Atom`.

**Raw text** follows a name. `!:` at the end of a line opens a block of it, which ends at the first line that is not indented deeper than the `Group` around, like other `Block`s. A quote directly after a name opens a short form that ends at the next `"` outside a hole:

```water
let page = html!:
  <h1>{title}</h1>
  <ul>
    {for item in items:
      html!:
        <li class="{item.kind}">{item.name}</li>
    }
  </ul>

let rows = db.query(sql"select * from users where id = {id}")
```

* **Raw means raw:** Backslashes, quotes and `#` are plain text. Only `{`, `{{`, `}` and `}}` are special. `{2,3}` and `{2,}`, with nothing but digits and a comma, stand for themselves, so a pattern of `std.regex` needs no doubled braces for them.
* **Indentation:** The smallest indentation of the block's text lines is removed from each line; lines that begin inside a hole do not count. Blank lines stay as empty lines, except at the end. Every line ends with `\n`.
* **Holes** in a raw block may span lines and hold `Block`s, so `if` and `for` fit, and so does another raw block. After a `Block`, a line that starts with `else` goes on in the same hole, as a `Group` of its own like in a `Block`. The word must stand in the hole itself, not in brackets inside it:
```water
let page = html!:
  {if items.is_empty():
    html"<p>Nothing here</p>"
  else:
    list(items)
  }
```
* **Tree:** The same `text` node, after the name: `(group let page = html (text ...))`. Each line starts a new string, so every string has an exact source position. The short form is always a `text` node, even without holes, which keeps text and code apart: a `sql` macro can pass every hole as a parameter.

### 1.8 Round-Trip Guarantee

Printing a reader tree and reading it back produces an identical tree. To preserve this invariant, the printer emits whitespace around operator `<` and no whitespace between an identifier and `(angles ...)`, separates `#` comments from directives, writes `! :` when a `Block` follows the operator `!`, and puts the closing bracket on a line of its own after a raw block. The test runner verifies round-tripping on every passing reader test.

### 1.9 Reader Errors

| Code | Meaning |
| --- | --- |
| `R001` | Character not allowed here |
| `R002` | Tab in leading indentation |
| `R003` | Unterminated string or character literal |
| `R004` | Invalid escape sequence |
| `R005` | Malformed number |
| `R006` | Unexpected indent |
| `R007` | Dedent does not match any open block |
| `R008` | `:` or `!:` at end of line without an indented body |
| `R009` | Unclosed bracket |
| `R010` | Unmatched closing bracket |
| `R011` | Comma outside brackets |
| `R012` | Empty item between commas |
| `R013` | Unexpected token following a block inside brackets |
| `R014` | Character literal does not hold exactly one character |
| `R015` | Reserved token |
| `R016` | A hole in a text is empty, holds more than one expression, or is not open |
| `R017` | Nested too deeply, or too many operators in one expression |

The reader stops at the first error. Positions are 1-based `line:column`, with columns counted in Unicode scalar values.

---

## 2. The Core Grammar

The core grammar operates on reader trees, not raw text. Notation: `'x'` is an atom, `( ... )` in quotes is a bracket node, `BLOCK(x)` is a `Block` whose `Group`s each match `x`, `{x}` is zero or more, `[x]` is optional.

### 2.1 Reserved Words

```text
and      as       break    cap      catch    comptime const    continue else
false    fn       for      if       import   in       inout    is       let
macro    match    not      or       quote    return   sink     struct   then
true     type     var      while    with

```

Reserved words cannot name a variable, type, function, or field in a declaration (`G011`). `comptime` belonged to an older version, and only leads to an error that says what to write. They are permitted after `.` and as named argument labels (e.g., `fs.read(path, in: scratch)`). `self` and `Self` are contextual identifiers, not reserved words. So is `error`: it declares an error type at the start of an item if a name follows, and is an ordinary name everywhere else (`log.error("...")`). `enum` works in the same way. `new` only means something behind the `=` of a `type` with a type after it, so functions and variables can be called `new`. `test` starts a test at the start of an item, and is an ordinary name everywhere else (`test.MemFs.new()`).

### 2.2 Items

```ebnf
file      = {item}
item      = import | cimport | fn | struct | error | enum | impl | capdecl | capbundle | alias | newtype | const | macro | test | macrocall | attribute
import    = 'import' path ['as' NAME]
cimport   = '#import' STRING ['as' NAME] [BLOCK('blocking' ':' '[' [NAME {',' NAME}] ']')]
fn        = 'fn' (NAME | '+' | '-' | '*' | '/') [generics] '(' {param} ')' ['->' type] BLOCK(stmt)
generics  = '<' NAME {NAME} '>'
param     = 'self' | NAME ':' [mode] type
mode      = 'let' | 'inout' | 'sink'
struct    = 'struct' NAME [generics] BLOCK(member)
error     = 'error' NAME [generics] [BLOCK(member | case)]
case      = NAME [BLOCK(field)]
enum      = 'enum' NAME BLOCK(NAME)
member    = field | fn | attribute
field     = ['private'] NAME ':' type ['=' expr]
impl      = 'impl' path ['<' {typearg} '>'] 'for' NAME BLOCK(fn)
capdecl   = 'cap' NAME [generics] BLOCK(capsig)
capbundle = 'cap' NAME '=' path [limits] {'+' path [limits]}
limits    = '.limit' '(' {NAME ':' (rule | '[' {rule} ']' | 'true')} ')' | ('.stdin' | '.stdout' | '.stderr') '(' ')'
rule      = STRING
capsig    = 'fn' NAME '(' {param} ')' ['->' type]
alias     = 'type' NAME [generics] '=' type
newtype   = 'type' NAME [generics] '=' 'new' type [BLOCK(fn | attribute)]
const     = 'const' NAME [':' type] '=' expr
macro     = 'macro' NAME '(' {NAME} ['..' NAME] [NAME ':' 'Typed'] {NAME ':' captype} ')' BLOCK(stmt)   # captype: a type that starts with 'cap'
attribute = '@' NAME ['(' {any} ')' | text]
test      = 'test' STRING ['(' {param} ')'] BLOCK(stmt)
path      = NAME {'.' NAME}

```

* Parameter modes follow the colon, matching `cap`: `cfg: inout Config`. `[choice]`
* Bare `self` desugars to `self: Self`. Mutating or consuming receivers are written `self: inout Self` and `self: sink Self`.
* A `test` with parameters is a property test; the runner generates arguments and shrinks failures. `[choice]`
* An `error` is a struct that `?`, `??` and `else` treat as a failure (2.6). Without a `Block` it has no fields, and its name alone is its value: `return NotFound`.
* An `error` with a `case` is a group of errors (2.6).
* An `enum` is a type with a few names as its values (2.6). A line with anything but one name is an error (`G007`).
* `type A = Int` is another name for `Int`, and `type A = new Int` is a type of its own (2.6). `new` takes the whole type to its right, also `Int | Str`.
* `private` and `impl` are ordinary names everywhere else. What they mean is in [permissions.md](permissions.md).
* A sign as the name of a function is for the [operators of a struct](#operators-of-a-struct), and an error elsewhere (`G007`).
* An `attribute` stands on a line of its own before the item or member that it changes (2.8). As the last `Group` it is an error (`G001`).

### 2.3 Types

```ebnf
type      = type0 {'|' type0}
type0     = type1 ['?']
type1     = path ['<' {typearg} '>'] | 'cap' path ['<' {typearg} '>' | limits]
          | '[' type ']' | '(' ')' | '(' type ')'
          | 'fn' '(' {[mode] type} ')' ['->' type]
          | NAME '(' {any} ')'
typearg   = type | INT

```

`A | B` is a union, `[T]` is a slice, and `()` is the unit type. A function with `-> Never` does not return, like `proc.exit(1)`; `Never` stands nowhere else. A function type's return type consumes everything to its right: `fn() -> A | B` returns a union. `T?` is short for `T | None`, where `None` is built in and has one value, also written `None`. The `?` belongs to the single type before it, so `fn() -> Int?` returns an `Int?`, and `A | B?` is `A | B | None`. A name followed by `( )` is a macro call that must expand to one type (section 2.8).

### 2.4 Statements

```ebnf
stmt      = ('let' | 'var') NAME [':' type] '=' expr ['else' ['(' NAME ')'] BLOCK(stmt)]
          | place assignop expr
          | ('return' [expr] | 'break' | 'continue') ['if' expr]
          | 'while' expr BLOCK(stmt)
          | 'for' NAME 'in' expr BLOCK(stmt)
          | 'with' NAME '=' path ['<' {typearg} '>'] BLOCK(fn | barefn)
          | 'with' NAME [':' path ['<' {typearg} '>']] '=' expr
          | 'with' NAME {',' NAME} [BLOCK(stmt)]
          | macrocall
          | 'assert' expr
          | expr ['else' ['(' NAME ')'] BLOCK(stmt)]
barefn    = 'fn' NAME [generics] '(' {NAME} ')' BLOCK(stmt)
assignop  = '=' | '+=' | '-=' | '*=' | '/=' | '%=' | '&=' | '|=' | '^=' | '<<=' | '>>=' | '+%=' | '-%=' | '*%='
place     = NAME | place '.' NAME | place '[' expr ']'

```

**Types of variables:** The type after a name can be left out wherever the value has one: `let n = xs.len()`, `var best = find(xs, 7)`. `[]` and `Map()` do not say what they hold. A variable that starts as one of them gets its type from the first later use that says it:

```water
var names = []
for user in users:
  if not names.contains(user.name):
    names.push!(user.name)
```

* `assert x == 1` is `assert(x == 1)`. The word is not reserved: this form needs a value, a name or a `-` right after it, or brackets with an operator, `is`, `and` or `or` behind them. So `assert (a or b) and c` takes the whole condition, and `assert = 3` is an assignment. `[choice]`
* Such a use stores or compares an element, or gives the variable to something with a known type: a parameter, a field, a result, or another variable. It is the first one in the order of the text, whether or not it runs, and all others must agree with it.
* In front of that use, only `len`, `is_empty`, `clear` and conversion to text are allowed. Anything that needs the elements is an error there, and so is a block that ends without such a use (`E113`).
* `None`, function literals and generic structs other than `Map` still need a type if their value does not say it: `var best: Int? = None`. The parameters and the result of a function and the fields of a struct always have written types.

**One-line exits:** `return x if ready`, `break if done` and `continue if x < 0` are short for an `if` with that statement as its whole `Block`, and have the same tree. The condition comes first when the program runs: `return xs[0] if xs.len() > 0` never fails.

```water
fn first(xs: [Str]) -> Str:
  return "" if xs.is_empty()
  xs[0]
```

* There is no `else` (`G008`). To choose between two values, the choice is the value: `return if c then a else b`.
* `return if c` returns `()` when `c` is true. An `if` right after `return` starts a value only if the line has a `then` or ends in a `Block`.
* Only these three statements have the short form.

`_` is allowed as the name in `let` and `for`. The value of a `Block` is its last statement if that statement is an expression, and `()` otherwise.

### 2.5 Expressions

Precedence from loosest (0) to tightest (14):

| Level | Operators | Associativity / Fixity |
| --- | --- | --- |
| 0 | `=>` | takes everything to its right; not an operand |
| 0 | `all x in xs:` `any x in xs:` | takes everything to its right; an operand of `or`, `and` and `not` |
| 0 | `\|>` | left; a step follows, and not an operand |
| 1 | `or` | left |
| 2 | `and` | left |
| 3 | `not` | prefix |
| 4 | `==` `!=` `<` `<=` `>` `>=` `is` | none (`G010`), but `a < b <= c` is a row; a type follows `is` |
| 5 | `..` `..=` | none (`G010`) |
| 6 | `??` | right |
| 7 | `|` | left |
| 8 | `^` | left |
| 9 | `&` | left |
| 10 | `<<` `>>` | left |
| 11 | `+` `-` `+%` `-%` | left |
| 12 | `*` `/` `%` `*%` | left |
| 13 | `-` `~` `catch` | prefix |
| 14 | `.name` `(args)` `.name!(args)` `[index]` `<types>` `?` | postfix |

**Comparisons in a row:** `0 <= x < n` means `0 <= x and x < n`, but `x` runs only once. The parts run from left to right, and the first comparison that is false ends it, so what comes after it does not run. Any number can follow each other if all go in one direction: `<` with `<=`, or `>` with `>=`. Everything else is an error (`G010`): `a < b > c` is hard to read, and `a == b == c` could also compare a `Bool` with `c`. Write `and`, or parentheses. It works for all types that have an order: numbers, `Char` and `Str`. A failed `assert 0 <= x < n` shows the two values that did not fit. `[choice]`

A [call without parentheses](#calls-without-parentheses), `f g(x)`, is a prefix too: `f` reaches as far as `catch` in its place would.

Unlike C, bitwise operators bind tighter than comparisons, so `flags & MASK == 0` parses as `(flags & MASK) == 0`. `a && b` and `a || b` are errors (`G002`) that say to write `and` or `or`, and `!a` one that says `not`.

```ebnf
each      = ('all' | 'any') NAME 'in' expr {',' NAME 'in' expr} ':' expr
primary   = NAME | literal | text | 'true' | 'false' | '(' ')' | '(' expr ')' | '[' {['..'] expr} ']'
          | if | match | lambda | short | quote | macrovalue | catch
text      = 'text' of {STRING | '{' expr '}'}
short     = NAME '=>' expr | '(' {NAME} ')' '=>' expr
arg       = [LABEL ':'] (expr | '_') ['!']
call      = expr '(' {arg} ')' [BLOCK(stmt) | later | short] | path (BLOCK(stmt) | later | short)
path      = NAME | expr '.' NAME | path '<' {type} '>'
later     = call | macrovalue | catch
pipe      = expr '|>' step
step      = path ['<' {typearg} '>'] ['(' {arg | [LABEL ':'] '_'} ')'] ({'?'} | short)
          | '.' NAME ['<' {typearg} '>'] ('(' {arg} ')' {'?'} | ['(' {arg} ')'] short)
if        = 'if' expr BLOCK(stmt) [else] | 'if' expr 'then' expr 'else' expr
else      = 'else' BLOCK(stmt) | 'else' if
match     = 'match' expr BLOCK(arm)
catch     = 'catch' [most] expr | 'catch' [most] BLOCK(stmt) ['else' ['(' NAME ')'] BLOCK(stmt)]
most      = '.' 'limit' '(' 'max_bytes' ':' expr ')'
lambda    = 'fn' '(' {param} ')' ['->' type] BLOCK(stmt)
quote     = 'quote' BLOCK(any)

```

* **`else` attachment:** `else` is a separate `Group` immediately following a `Group` that ends in an `if` (including `let x = if ready:` or `return if ready:`). Inside brackets there is no following `Group`, so an `if` inside brackets cannot have an `else`.
* **`else` after a `catch` block** is a `Group` of its own in the same way. Section 2.9 describes `catch`.
* **One-line choice:** `if c then a else b` needs its `else`, which stands in the same `Group`. Only the chosen side runs. There are still no one-line blocks after `:`; the condition of [`all` and `any`](#all-and-any) is a value.
* **Parts:** `s[a..b]` is the part of a text or a list from `a` up to `b`, without `b`, and `s[a..=b]` includes it. `s[a..]` goes to the end. A part is no copy. A place outside stops the program. A range without an end is only allowed as an index, and `a` can hold everything that binds tighter than `..`: `s[n + 1..]`.
* **Lists in a list:** In `[a, ..xs, b]`, `..xs` stands for all items of the list `xs`. Any expression can follow the `..`, and it goes to the end of the item: `["ls", ..if all then ["-a"] else [], dir]`. `xs` has to be a list of the same type, and stays as it is. The items move if nothing uses `xs` afterwards, and are copied otherwise. The rules of a [limit](permissions.md) are written one by one.
* **Text:** The value of a `text` node is a `Str`. Each hole is converted as `str(value)` does it, from left to right. There are no format options; call a function for that. Test names, `#import` and patterns take strings without holes.
* **Short functions:** `xs.map(x => x.name)`, `xs.fold(0, (sum, x) => sum + x)`, `run(() => tick(clock))`. The parameter types come from the function type that is expected there, and it is an error if there is none. The result type comes from there too, or from the body where a generic function leaves it open; such a body cannot use `?`. Everything else is as for `fn` literals, including what they may capture. A body with statements needs the `fn` form.
* **In-place mutation `[choice]`:** `!` at the end of an argument marks what the call changes: `parse_line(cfg!, line)`, `fill(user.tags!, 3)`, `grow(x: xs[0]!)`. In front of it is a variable, or a field or an element of one (`E104`), and nothing follows it in the argument (`G005`). For mutating methods (`self: inout Self`), `!` stands between the name and the arguments: `items.push!(3)`, `reader.next!(buffer)?`. It is an error for other methods. The receiver is a variable or a part of one, or a temporary value, so that `builder().row!().cell!("a")` works. The old forms `parse_line(&cfg, line)` and `&items.push(3)` are errors (`G014`). `water migrate 0.6` rewrites the first and `water fmt` the second. `&` is only the operator for bits. `water lint` and the editor warn (`W007`) about an `inout` parameter that never changes, because neither it nor its calls need to say so. Functions of an `impl` or a handler, and functions that are used as values, are left out: there, something else asks for the `inout`.
* **Left to right:** The parts of an expression run in the order in which they are written, also arguments with labels. In `a[f()] = g()`, `a[f()] += g()` and `a[f()].push!(g())`, `f` runs before `g`. The item `a[...]` is looked up after both, so `g` may change the list, and an index out of range stops the program after `g` ran. For `+=`, it is read then too.
* **One change at a time:** If one part of an expression changes a variable, no other part may use it (`E106`), so the reader never has to know the order: `x.next!() + x.n` and `f(x!, x!)` are errors. A call that changes a variable runs after its arguments, which allows three more forms:
  * The arguments may read the variable: `out.put!(out.len())`. What they give must be finished, that is, no part of the variable any more. A number, a new string or a copy is; `out.put!(out.name)` and `xs.push!(xs[0])` are errors, and so is a function that uses the variable.
  * The last part of a call that uses a variable may give it to a `sink` parameter: `parts[x.id % 2].put!(x)` and `store(x.id, x)`. The parts before it must be finished with it in the same way, so `store(x.name, x)` is an error, and so is `store(x, x.id)`, where a later part still needs it.
  * One argument may change it, if no other argument mentions it: `out.line!(out.next!())`. The call must then change the variable itself or a field of it, not an element.
* **Blocks in headers:** After `if`, `while`, `for` and `match`, the `Block` belongs to that statement and never to a call or macro in the expression. Parentheses change that.
* **Struct construction `[choice]`:** Structs are constructed with labeled calls: `Point(x: 1, y: 2)`. Braces `{ }` have no meaning in the core grammar and are reserved for macros.

#### Calls without Parentheses

A function that takes another function as its last argument can be called without the parentheses around that one. What stands behind it runs when the function that is called decides so:

```water
timed("load") read_all(files)  # timed("load", () => read_all(files))
let page = scope.spawn load(url)
let names = users.map user => user.name  # users.map(user => user.name)

column(gap: 8):
  label("Name")
  field.input!(name)

scope.spawn:
  log.info("in the background")
```

* **`f g(x)`:** behind `f` or `f(args)` stands a call, a macro call that has a `Block` or text, or a `catch`. It becomes a function without parameters that gives the value of the call. All of it runs later, also the arguments: `f g(h())` calls `h` when `f` calls its function.
* **`f x => value`:** a [short function](#25-expressions) stands there, as in `xs.fold(0) (sum, x) => sum + x`. It takes everything to its right, as it does inside of parentheses: `xs.map x => x + 1` is `xs.map(x => x + 1)`. It ends at a [`|>`](#pipes), and where the expression does: at a bracket that closes, a comma, a `then` or `else`, or the `Block` of an `if`, `while`, `for` or `match`. It stays on one line, except inside of brackets; an operator or a `.` at the start of the next line is an error (`G005`).
* **Nothing else:** `f x` and `f 1` are errors (`G005`), because nothing in them could run later. To pass a value or a function that is there already, write `f(x)`.
* **How far it reaches:** as far as `catch` does. `f g(x).h()[1]` is `f(() => g(x).h()[1])`, and `f g(x) + 1` is `f(() => g(x)) + 1`. A `?` belongs to the call that runs later, too. For the result of `f`, write `(f g(x))?`, or give it a name first. Behind it, no further argument can follow.
* **`f:` with a `Block`:** the `Block` is the function, and its last line is the value.
* **Which parameter:** the last one that is not a capability. For `f g(x)`, it has to be a function without parameters (`E118`). One that gets values needs names for them, as in `xs.map x => f(x)`.
* **What it may use:** the same as a function literal in the same place. It gets copies of the variables outside, so it cannot change them, and it can use capabilities only in `scope.spawn` and `scope.on_exit`.
* **What can be called this way:** a name, a member such as `scope.spawn`, or a call of one. Not an element (`fs[0] g()`) or something in parentheses.
* **Macros first:** `name:` and `name(args):` are macro calls if there is a macro with that name (2.8). A call of a method is always a function call.
* **In headers:** the `Block` behind `if`, `while`, `for` and `match` belongs to that statement (above), so there only the forms without one work: `if any_of(3) check(url):` and `if xs.any x => x > 2:`.
* **One form:** `water fmt` writes `f(() => g(x))` as `f g(x)` and `f(x => x + 1)` as `f x => x + 1`, or the other way round if the project [wants that](details.md#how-water-fmt-formats).

`catch` looks the same and is part of the language, because `return` and `?` in its `Block` leave the function around it. In a function that runs later, they cannot.

#### Open arguments

A call with `_` in place of an argument is a function that waits for it:

```water
let add_one = add(1, _)  # x => add(1, x)
let sums = xs.map(add(1, _))
let dashed = text.replace(_, "-")
let row = Row(id: 7, text: _)
```

* **What it is:** a function value like any other, `fn(Int) -> Int` for `add_one`. Each `_` is a parameter, from left to right: `add(_, _)` has two. A `_` can have a label.
* **Types:** the called function says what `_` is, so a `let` needs no type. If that depends on a type parameter, the other arguments or the place where the function goes can say it. Otherwise it is an error (`E113`), as in `let f = first(_)`.
* **The other arguments** run once, from left to right, when the function is made, and a value in front of a method too: `add(next(), _)` calls `next` once, however often the function runs. A `?` in them leaves the function around it. The function keeps copies, so a variable that changes later does not matter.
* **What it cannot do** is the same as for other function values. It gets no capabilities from outside (`E105`, `E108`) and changes nothing there, so `xs.push!(_)` and `f(x!, _)` are errors (`E104`). For an `inout` parameter, write `f(_!, 1)`. A parameter that is `sink` gets a copy.
* **Only whole arguments:** `f(_ + 1)` is an error (`E101`). To do something with the value, name it: `x => f(x + 1)`. The `_` belongs to the call whose parentheses it stands in: `f(g(_))` gives `f` a function.
* **In a pipe,** the `_` in the parentheses of a step is the place of the value: `x |> add(1, _)` is `add(1, x)`. Calls inside of these have open arguments: `xs |> .map(add(1, _))`.
* **No other way:** without the `_`, a missing argument stays an error (`E118`).

#### `all` and `any`

`all x in xs: x > 0` is `true` if the condition holds for every item, and `any x in xs: x > 0` if it does for at least one:

```water
fn is_sorted(xs: [Int]) -> Bool:
  all i in 0..xs.len() - 1: xs[i] <= xs[i + 1]

fn has_pair(xs: [Int], sum: Int) -> Bool:
  any i in 0..xs.len(), j in i + 1..xs.len(): xs[i] + xs[j] == sum
```

* **What it goes over** is what a `for` can: a range, a list, a map. Without items, `all` is `true` and `any` is `false`.
* **It is a loop** that ends with the first answer, and no function value. So the condition can use capabilities and `?`, which leaves the function around it.
* **Several names** are loops in each other, and a later one can use the names before it. `all i in a, j in b: c` is `all i in a: all j in b: c`.
* **How far the condition goes:** to the end of the line, the item in brackets, or to `then`, `else` or the `Block` of an `if`. `all x in xs: a and b` is about `a and b`, and parentheses end it earlier: `(all x in xs: a) and b`.
* **Where it stands:** where a value can start, and after `and`, `or` and `not`. Elsewhere it needs parentheses: `(any x in xs: x > 0) == found`.
* **On one line `[choice]`:** This is the only `:` with something after it that is no label or type. What follows is one condition, not a `Block`, so statements cannot stand there, and nothing else gets such a form.
* **Ordinary names:** `all` and `any` are not reserved. They only have this meaning in front of a name and `in`, so `xs.all(x => x > 0)` and a variable `all` still work.

#### Pipes

`x |> f` is another way to write `f(x)`. It lets calls stand in the order in which they run:

```water
let note = req.body
    |> Draft.from_json?
    |> check(limits, _)?
    |> notes.add
```

| Step | Call |
| --- | --- |
| `x \|> f` | `f(x)` |
| `x \|> f(a)` | `f(x, a)` |
| `x \|> f(a, _)` | `f(a, x)`, but `x` runs before `a` |
| `x \|> Note(id: 1, text: _)` | `Note(id: 1, text: x)` |
| `x \|> web.read<Note>` | `web.read<Note>(x)` |
| `x \|> .f(a)` | `x.f(a)` |
| `x \|> f?` | `f(x)?` |

* **The value runs first,** and once, wherever its place is. There is no function value and no other cost, and everything else is as in the call: types, labels, `sink`, and capabilities that are left out. A value that may be an error is one for the next step too, so it usually needs its `?`.
* **Methods** have a dot in front, and parentheses or a function: `text |> .trim() |> .split(",")` is `text.trim().split(",")`. A name without a dot is never a method, so a new function cannot change what a step calls. `[choice]`
* **`_`** is one whole argument. A second one is an error (`G017`), and so is a part of one, as in `f(_ + 1)` (`E101`). In a call inside of an argument, it is an [open argument](#open-arguments) of that call: `x |> f(g(_))` is `f(x, y => g(y))`.
* **A step ends with its call** and any `?`. An operator, a member, an index or another call after it is an error (`G017`), because `x |> f + 1` could be read in two ways. Parentheses go on with the value: `(x |> f) + 1`. In front of the first `|>`, everything belongs to the value: `a ?? b |> f` is `f(a ?? b)`, and `catch f() |> g` is `g(catch f())`. In `if c then a else b |> f`, the pipe belongs to `b`.
* **A function without parentheses** goes up to the next `|>`: `xs |> .map x => x + 1 |> .filter x => x > 2` is `xs.map(x => x + 1).filter(x => x > 2)`. A pipe that belongs to the function needs parentheses, as in `xs.map(x => x |> f)`. The method in front of it needs none.
* A step is a function, and no macro, function literal or method with `!`. `x! |> f` is an error (`G005`): a pipe passes a value on.

**Units:** `16.mb` is a number of bytes, and `50.ms` a time, a `Duration`. `kb`, `mb` and `gb` count by 1024, and times have `ns`, `us`, `ms`, `s`, `m` and `h`. They stand directly after a whole decimal number in the source, also in a pattern; `x.ms` is a field and `5.s()` a call.

#### Times: `Duration`

A `Duration` is a span of time. Everything in the library that waits, measures or has a timeout takes one, so `clock.sleep(64.kb)` and `clock.sleep(5)` do not compile.

```water
fn retry(attempt: Int, clock: cap Clock) -> Int:
  let wait = min(attempt * 250.ms, 1.m)
  let start = clock.monotonic()
  clock.sleep(wait)
  (clock.monotonic() - start) / 1.ms
```

* **In and out:** A number becomes a time with a unit, `n * 1.ms`, and a time becomes a number when it is divided by one: `t / 1.ms` is how many whole milliseconds it has.
* **Calculating:** `+`, `-`, `%` and comparisons take two times. `*` and `/` also take a time and an `Int`: `2 * t`, `t / 4`. Everything else is an error (`E100`).
* **As text** it is `1h 2m 3.5s`, `250ms` or `0s`. `"1h 30m".parse_duration()` reads that, and also `90s` or `1.5h`. It gives a `Duration` or a `ParseError`.
* It is a whole number of nanoseconds in 64 bits, which is enough for 292 years in both directions. It costs the same as an `Int`, and an overflow stops the program.

**Values for other code:** The argument `env:` can be a list of names with values in braces, `env: {cpu: 95, stage: "prod"}`. Only `eval` takes one. [permissions.md](permissions.md) describes it.

### 2.6 Match

```ebnf
arm       = pattern ['if' expr] '->' expr
          | pattern ['if' expr] BLOCK(stmt)
pattern   = '_' | value {'|' value} | [NAME ':'] type | NAME ':' '_' | [NAME ':'] apart
apart     = path ['<' {typearg} '>'] '(' {NAME [':' pattern]} ')'
value     = literal | NAME {'.' NAME}
literal   = INT | '-' INT | FLOAT | '-' FLOAT | STRING | CHAR | 'true' | 'false'

```

```water
match load_config(path, fs):
  cfg: Config -> run(cfg)
  IoError -> retry()
  e: ParseError:
    log(e)
    exit(1)
```

A bare name in a pattern is a type or a constant that is declared somewhere, never a catch-all variable binding; to bind anything, write `other: _`. Any other name is an error, and so is a variable, so a misspelled name never matches everything. `[choice]`

```water
const TAB = 9
const NEWLINE = 10

match byte:
  TAB | NEWLINE | 32 -> skip()
  ascii.QUOTE -> text()
  _ -> word()
```

* Constants stand for their values. They combine with `|` and with literals, and one from another module is written `module.NAME`.
* The constant must be a literal, or the name of another such constant. One that is computed cannot be a pattern.
* The constant keeps its type: `const A: U8 = 1` never matches an `Int`.
* A pattern lists either types or values, not both. A name that is both a type (a type parameter) and a constant is an error.
* A value that an earlier arm without a guard lists, or that one arm lists twice, is an error, however it is written: `16`, `0x10` and a constant for it are the same value.
* Values cover a type only if they are all there is, as for `Bool`. Matching an `Int` still needs `_`.

A pattern can take a struct apart:

```water
match instruction:
  Add(dst, a, b) -> emit(dst, a, b)
  Move(dst, from: Const(value)) -> load(dst, value)
  Jump(to: 0) -> restart()
  whole: Call(args) -> check(whole, args)
  _ -> skip()
```

* A name inside the parentheses is a field, and it binds a variable with that name. The order does not matter, a name that is no field is an error, and fields that are not listed are ignored. `[choice]` Binding by position would let two fields of the same type swap without an error.
* `field: pattern` tests the field with an ordinary pattern. A bare name there is a type or a constant, as everywhere: `op: ADD` compares, and `value: Int` tests a type. `from: source: _` binds the field `from` to another name.
* An arm covers its type only if none of its field patterns can fail.
* Alternatives with `|` cannot take anything apart. `[choice]`
* A macro with that name wins over a struct, as in types.

The first `->` in an arm terminates the pattern, so a function type inside a pattern must be parenthesized.

#### Optional Values and Errors

`None` and the types declared with `error` are the *failures* of a union, in whatever order it lists its members. All other members are its *value*. If several are left, the value is their union.

```water
error NotFound
error BadLine:
  line: Int

fn load(path: Str, fs: cap Fs) -> Config | NotFound | BadLine:
  let text = read(path, fs) else:
    return NotFound
  let name = field(text, "name") ?? "unnamed"
  let port = number(field(text, "port") ?? "80") else(err):
    log("bad port: {err}")
    return BadLine(line: err.line)
  Config(name: name, port: port, limits: limits(text)?)
```

| Form | On a value | On a failure |
| --- | --- | --- |
| `x?` | the value | returns the failure from the function, whose result type must have room for it |
| `a ?? b` | the value | `b`, which is evaluated only then |
| `let x = a else:` | `x` is the value | runs the `Block` |
| `let x = a else(err):` | `x` is the value | runs the `Block`, where `err` is the failure |

* All four need a union with at least one failure and at least one value (`E100`).
* **No error is dropped:** A statement whose value may be an error, such as `fs.write(a, b)` alone, is an error itself (`E139`). `let _ = fs.write(a, b)` says that it does not matter. Only `ch.send(val)` may stand alone (2.9), and so may a value that can be `None`.
* **`??`** gives the value's type, and `b` must fit it. If `b` can fail as well, so can the result: `find(a) ?? find(b)` is optional, and `find(a) ?? find(b) ?? 0` is not. It binds looser than arithmetic and tighter than comparisons: `n ?? 0 > 3` is `(n ?? 0) > 3`, and `n ?? 1 + 2` is `n ?? (1 + 2)`. `[choice]`
* **`else` of a `let`** stands in the same `Group` as the `let` or `var`. Its `Block` must not reach its end (`E127`): it ends with `return`, `break`, `continue`, or a call that never returns. The variable does not exist in it. The type can be left out; if it is written, it is the type of the variable, without the failures.
* **`else(err)`:** `err` exists only in the `Block`. Its type is the union of all failures, or the single one there is. If that is only `None`, naming it is an error (`E127`).
* A failure that was allocated in an arena is copied out when `?` returns it, and before the `Block` of an `else(err)` runs.
* `x.value_or(b)`, `x.has_value()` and `x.expect(msg)` divide a union in the same way.

The same `else` can follow an expression on its own: `log.write(line) else(err):`. At the end of a function or block, the value of the expression is the value of the whole.

#### Groups of Errors

```water
error FsError:
  path: Str  # every member has this
  Denied
  NotFound
  Other:
    msg: Str  # only this one has it

fn load(path: Str) -> Str | FsError:
  return FsError.Denied(path: path) if path.starts_with("/etc")
  read(path)?

fn title(path: Str) -> Str | FsError:
  match load(path):
    text: Str -> text
    FsError.NotFound -> "untitled"
    e: FsError -> e
```

* **Members:** A line with a type is a field that all members have. A bare name, or a name with a `Block` of fields, is a member. Each member is an error type of its own with the shared fields first, and is always written with the name of the group.
* **The group** is the union of its members. So `?`, `else`, `is` and `match` work on it as on any union, and a function can promise less with `-> Str | FsError.NotFound`. There is no value that is only an `FsError`.
* **Shared fields** can be used without knowing the member: `e.path`. This works for every union whose members are structs that have a field with the same name and type at the same place.
* A member with a single field can be made without its name: `MailError.Transport(err)`.
* A group has no type parameters and no functions, and its members are not groups.

#### Enums

```water
enum When:
  Auto
  Never
  Always

struct Options:
  color: When = When.Auto

fn colored(o: Options, is_terminal: Bool) -> Bool:
  match o.color:
    When.Auto -> is_terminal
    When.Never -> false
    When.Always -> true
```

* **A value** is one of the names, always written with the name of the type, and from another module with the module too: `args.When.Auto`. It has no fields and no parentheses, and it is converted to text as it is written: `When.Auto`.
* `match` has to cover every name or have a `_`. A type of its own keeps out plain numbers and the names of another `enum`.
* `==`, `is`, constants, default values, `When?` and keys of a `Map` work as for other types. `<` does not, and there are no numbers behind the names. A `match` gives a number or a text where one is needed.
* `@json` before an `enum` turns it into JSON and back, see [library.md](library.md#json-for-structs-json).
* The type is the union of its names, so `When | Str` and `When.Auto | When.Never` are types too. For alternatives that carry values, use a union of structs.

#### Types of Your Own from Others

```water
type UserId = new Int
type OrderId = new Int
type Key = new Int | Str

fn load(id: UserId) -> Str:
  "user {id.value}"
fn shown(k: Key) -> Str:
  match k.value:
    n: Int -> "number {n}"
    s: Str -> "name {s}"
```

`load(UserId(7))` compiles. `load(7)` and `load(OrderId(7))` are errors (`E100`), although all of them are an `Int` in memory. The program has no cost for it: at run time the value is
what is inside, in the same register or the same bytes.

* **A value** is made with the name of the type, and nothing becomes one by itself: `UserId(7)`, also for a literal, and `Key("a")` or `Key(7)`. **`.value`** is what is inside, and can be assigned in
  a `var`. A pattern takes it apart, too: `UserId(value: 7) -> ...`.
* **As before:** `==`, keys of a `Map`, and `<` and `sort()` if the values inside have an order. All of these take two values of the same type. A text shows only what is inside: `"{UserId(7)}"` is `7`.
* **Calculating** works if a single type of numbers is inside. The table has `type Meters = new F64` as `m`:

| Code | Result |
|---|---|
| `m + m`, `m - m`, `m % m`, `-m`, for integers `m +% m` and `m -% m` | `Meters` |
| `m * 2.0`, `2.0 * m`, `m / 2.0` | `Meters` |
| `m / m` | `F64` |
| `m + 2.0`, `m * m`, `2.0 / m`, or `m` with another type made with `new` | an error |

  With a `Duration` inside, the plain number is an `Int`. `+=`, `-=`, `*=` and `/=` follow from that. For anything else use the values inside: `a.value * b.value`. A `Str` or a union with a number has none of these operators.
* **Functions** of the type inside are not there: `name.value.len()`, not `name.len()`. The type can have functions of its own in a `Block`, and an `impl`. A field there is an error (`G007`):

```water
type Celsius = new F64:
  fn from_f(f: F64) -> Self:
    Self((f - 32) / 1.8)
  fn is_hot(self) -> Bool:
    self > Self(30)
```

* **Inside** can be any type of values: lists, structs, functions, `Int?`, or another type made with `new`. A capability is an error (`E105`), and so is a type inside itself without a list (`E110`).
* **Parameters:** `type Id<T> = new Int` has a parameter that it does not use, so that `Id<User>` and `Id<Order>` are two types. `Id<User>(7)` makes one, or `Id(7)` where the type is known.
* `@json` before it reads and writes what is inside, see [library.md](library.md#json-for-structs-json). Random values in tests are made for what is inside, and shown like that.

#### Operators of a Struct

A function with a sign as its name says what the sign means for a struct:

```water
struct Vec:
  x: F64
  y: F64

  fn +(self, b: Vec) -> Vec:
    Vec(x: self.x + b.x, y: self.y + b.y)
  fn *(self, k: F64) -> Vec:
    Vec(x: self.x * k, y: self.y * k)
  fn -(self) -> Vec:
    self * -1.0

fn middle(a: Vec, b: Vec) -> Vec:
  a + (b + -a) * 0.5
fn fall(speed: inout Vec, dt: F64):
  speed += Vec(x: 0.0, y: -9.81) * dt
```

`a + b` calls `fn +` with `a` as `self`. It costs what a call of a method costs.

* **Which:** `+`, `-`, `*` and `/` take `self` and one more value. `-` with `self` alone is `-a`, and a struct can have both. They bind as they do for numbers.
* **The right side** can have another type, and so can the result. A plain number takes the type that the function asks for, so `v * 2` works. A struct has one `fn *`, as it has one function of any other name.
* **A number on the left** works for `*`: `2.0 * v` is `v * 2.0`. For the others it is an error (`E100`).
* **`+=`, `-=`, `*=` and `/=`** follow from the operator, whose result has to be of the same type. Nobody writes them.
* **`==`** compares the fields, as for every struct. `<`, `%` and the operators that wrap, such as `+%`, don't work on a struct.
* **No capabilities:** an operator takes none (`G007`), no side of it holds one (`E105`), and it calls nothing that needs one, also not through other functions (`E108`). It changes neither side.
* **Only structs** have them, also those with type parameters. An `error` has none, and a type made with `new` has those of what is inside (`G007`).
* **Generic code** asks for nothing: `sum += x` in `fn total<T>` works for every `T` with a `+`.

`x is T` tests whether a union holds a `T`, which may itself be a union: `result is NotFound | BadLine`. A test that is always true (`E102`) or never true (`E100`) is an error. Where the answer is known, a variable has the type that was found:

```water
if size is Int and size > 0:
  allocate(size)
if name is None:
  return
else:
  greet(name)
```

* This holds in the `Block`, in the `else`, and in the rest of an `and` or `or`, also with `not`. It applies to variables, not to fields or other expressions, and not to a variable that the code there changes.

A union cannot tell equal types apart. If a type parameter makes two of its members the same, that is an error (`E126`): `fn first<T>(xs: [T]) -> T?` cannot be called with a `[Int?]`. `Some<T>`, a struct with one field `value`, keeps them apart: `Some<Int?>?`.

---

### 2.7 Scoped Capabilities & Handlers (Algebraic-Effect Guarantees, Zero Continuation Overhead)

Instead of full algebraic effects with delimited continuations, Water provides **user-defined capabilities** (`cap`) paired with **lexically scoped handlers** (`with`). This gives the same core guarantees as algebraic effects—explicit effect tracking, pure-by-default functions, composable mocking/testing, and scoped resource control—while compiling down to direct static dispatch (or a single pointer-sized vtable when polymorphic) with zero heap allocations or stack-switching.

#### Declaring a Capability

A `cap` block declares a set of operations that represent an effect (I/O, logging, randomness, clock, database, etc.):

```water
cap Clock:
  fn now() -> Timestamp

cap Log:
  fn info(msg: Str)
  fn warn(msg: Str)
```

#### Requiring & Forwarding Capabilities

Functions that perform effects declare them as `cap` parameters. A function with no `cap` parameters is **statically guaranteed pure** (no I/O, no ambient global state, no FFI). That includes printing, which needs `cap Stdio`.

Capabilities come after the other parameters: `fn f(self, n: Int, clock: cap Clock)`. Another order is an error (`E129`). It applies to functions, methods, function literals and the functions of a `cap`. Calls to C functions follow it too.

For debugging there is `dbg(x)`. It writes `x` with its source position to standard error and returns `x`. It needs no capability, so a release build rejects it.

```water
fn expire_sessions(store: inout Store, clock: cap Clock, log: cap Log) -> Int:
  let cutoff = clock.now() - 24.h
  let removed = store.purge_before!(cutoff)
  log.info("purged expired sessions")
  removed
```

#### Limits

The capabilities of the system can be limited, in a type and in code:

```water
fn settings(name: Str, fs: cap Fs.limit(read: "config/**")) -> Str | FsError:
  fs.read("config/{name}.txt")

fn export(dir: Str, fs: cap Fs) -> () | FsError:
  with out = fs.limit(write: "{dir}/**")
  save_all()
```

What a limit does not name is not allowed, so neither of these can read anything else. A caller passes what it has if that allows at least as much; asking for more is an error (`E134`). A parameter without limits takes a limited capability too, whose limits stay in force. What is clear from constants is checked by the compiler, and everything else before each operation, whose error is then `FsError.Denied` or the like. Operations that return no error, such as `io.print`, stop the program.

| Capability | Limits |
| --- | --- |
| `Fs` | `read` and `write`: paths, such as `"config/**"`, `"*.txt"` or `"/etc/hosts"` |
| `Net` | `connect` and `listen`: addresses, such as `"*.example.com:443"` or `"127.0.0.1:*"` |
| `Env` | `read`: names of variables. `args: true` |
| `Proc` | `exec`: programs, as they are written in the call. `exit: true` |
| `Stdio` | written `Stdio.stdin()`, `Stdio.stdout()` and `Stdio.stderr()`, or `Stdio.limit(stdout: true, stderr: true)` |
| `Clock` | `monotonic_only: true` |
| `Sync` | `read: true` for `read`, `write: true` for `lock`, `write` and `set` |

[permissions.md](permissions.md) has the rules in detail.

#### Capability Bundles

A bundle groups several capabilities under one name:

```water
cap Service = Clock + Http + Log

fn send_event(url: Str, event: Str, svc: cap Service) -> () | NetErr:
  svc.log.info(event)
  svc.http.post(url, event)?
  ()
```

* **Meaning:** A bundle is a compile-time alias for the set of its members. It has no operations and no handler of its own. Bundles with the same members are the same type, whatever their names and order.
* **Members:** A member is reached by its capability's name in snake case, without the module: `svc.clock.now()`, and `svc.http_client` for `HttpClient`. Two members whose names would be equal, such as `HttpClient` and `HTTPClient`, are an error in the declaration.
* **Snake case:** All letters become lower case. An `_` goes before an upper-case letter that follows a lower-case letter or a digit, and before the last letter of a row of upper-case letters if a lower-case letter comes next. A digit never starts a word. `[choice]`

| Capability | Member | Capability | Member |
| --- | --- | --- | --- |
| `HttpClient` | `http_client` | `Http2` | `http2` |
| `HTTPServer` | `http_server` | `Http2Client` | `http2_client` |
| `UserDB` | `user_db` | `S3Store` | `s3_store` |

* **Composition:** A member may be another bundle, whose members then belong to this one directly (`svc.clock`, never `svc.infra.clock`). A bundle that contains itself, or that gets the same capability twice, is an error.
* **Members with limits:** `cap Input = Fs.limit(read: "in/**")` is a name for one capability with limits, and also the name of the member in a bundle: `cap Job = Input + Log` has `job.input`.
* **Slicing:** Where `cap Clock` or a smaller bundle is expected, a bundle that has those members can be passed.
* **Too wide:** `water lint` and the editor warn (`W005`) if a function uses only one member of a bundle, or nothing of what it asks for: `` `build` takes `System` (Env + Fs + Proc), but only uses `Fs` ``. What it passes on counts as used if the other function needs it. Tests, handlers, functions of an `impl` and functions that are used as values are left out, and so is a parameter with `_` in front of its name. For `main`, the warning is about all of `Net`, `Fs` or `Proc` where the program can only use a certain part.
* **Representation:** A bundle is a list of capability pointers on the stack. It follows the escape rules of a single capability and never uses the heap.

The members are plain paths, so a capability with type parameters, such as `Store<T>`, cannot be in a bundle.

#### Lexical Auto-Threading

A call may leave out `cap` parameters, which are always at the end of the callee's parameter list. The compiler passes capabilities that are in lexical scope there:

```water
fn handle_signup(url: Str, svc: cap Service) -> () | NetErr:
  send_event(url, "signup")?  # passes `svc`
  ()
```

* **Sources:** The sources are `with` bindings and the enclosing function's `cap` parameters. A variable made with `let` is not one, and neither is a binding whose name is hidden by a later one. The functions of a handler also see the sources around the `with`. A function literal sees only its own parameters.
* **Search:** Blocks are searched from the innermost outwards, and the parameters come last. The first block with a source for the parameter's type decides. A bundle that contains the capability is a source for it.
* **Bundle parameters:** If one source has every member still missing, it gives them all. Otherwise the block's sources give single members, and the search goes on outwards for the rest. So a `with clk = Clock:` inside a function that has `svc: cap Service` replaces the clock, and `svc` still gives the rest. `[choice]`
* **Explicit arguments:** An argument that is written always wins. With labels, any of the trailing capabilities can be given and the others left out.
* **Ambiguity:** If two sources in the deciding block fit, the call is an error and must name one.
* **Missing capability:** If no source fits and no caller has one either, the error names the missing capability and every call on the way to its use.
* **Hygiene:** Sources follow the rules for names in macros (section 2.8). A handler that a macro's template binds is not a source for the caller's code, and the caller's capabilities are not sources for calls in the template.

If the function has no source, it asks its own callers in the same way, without listing the capability. `main` lists all of them, and opens them with `with fs`. See [permissions.md](permissions.md#from-the-scope).

#### Lexical Handlers (`with`)

`with` is a binding statement, like `let`. It binds a capability handler for the rest of the enclosing block, and its own `Block` holds the handler's functions. The handler cannot escape the enclosing block (enforced by the same escape analysis used for [arenas](library.md#arenas)):

```water
test "expires old sessions":
  var store = Store.with_sample_data()
  with clk = Clock:
    fn now():
      Timestamp.from_unix(1_700_000_000)
  with log = Log:
    fn info(msg: Str):
      ()
    fn warn(msg: Str):
      ()
  let n = expire_sessions(store!, clk, log)
  assert(n == 2)
```

A handler for a capability of the system (`Fs`, `Net` and so on) can leave functions out. Calling one of them stops the program. In a test, a handler for any capability can. Every other handler needs all functions of its capability.

A function of a handler can leave out its types. They are then those of the capability:

```water
with site = http.App:
  fn handle(req):
    web.text("hello")
```

* **All or none `[choice]`:** `fn handle(req: http.Request):` and `fn handle(req) -> http.Response:` are errors. `fn now():` has no types to write, so its result is the one of the capability.
* **What stays written:** A function with an `inout` parameter or a capability as a parameter needs its types (`E105`), because these say what else it can change or reach.
* **Only here:** Functions of an `impl` and all others have their types.
* **Less than the capability says:** A function of a handler or an `impl` that writes its result can return a part of the capability's union. Where the capability has `-> Response | HttpErr`, `-> Response` is
  enough, and so is `-> Int` for `-> Int?`. Whoever calls it through the capability still has to expect all of it. The parameters are the same, and a function as a value needs exactly its type.
* **One form:** `water fmt` leaves the types out, or writes them if the project [wants that](details.md#how-water-fmt-formats).

A handler for a generic capability names its type arguments: `with s = Store<Int>:`.

`with NAME = value` binds a capability that already exists, for the rest of the block, and makes it a source for auto-threading. With a type, `with NAME: Cap = value`, it becomes that capability. A struct needs the type, because it can implement several: `with mailer: Mailer = FakeMailer.new()`. What `limit` gives does not: `with out = fs.limit(write: "out/**")`. The value may be a parameter, a bundle's member (`with clock = svc.clock`), or `Scope.default()` (section 2.9).

`with fs, net` binds the same capabilities under the same names once more. In `main`, that opens them for functions further down, [which do not get them otherwise](permissions.md#from-the-scope). With a `Block`, `with fs, net:`, it holds for that block, whose last line is its value; `return`, `break` and `?` work as in every block. The forms with `=` have no such block, because the one of `with log = Log:` holds functions.

#### Guarantees Provided

* **Explicit effect boundaries:** Looking at a function signature tells you every external effect it can trigger.
* **Non-escaping handlers:** Because a handler, and a struct that holds it, cannot leave the block that binds it, a handler's captured state is always stack-allocated and safe without GC or lifetimes.
* **Combined with anonymous unions:** Errors and early aborts are handled by `A | B` unions and `?`, while ambient dependencies and side effects are handled by `cap` + `with`. Together they cover ~95% of algebraic effect use cases without runtime continuation capture.

---

### 2.8 Metaprogramming, Macros & Comptime

Water's metaprogramming has two complementary layers: **hygienic reader-tree macros** (operating on syntax before typechecking) and **constants** (values that ordinary functions compute during compilation).

#### Macro Invocation Forms

```ebnf
macrocall  = NAME {any} BLOCK(any) | NAME ['(' {any} ')'] text
macrovalue = NAME BLOCK(any) | NAME '(' {any} ')' BLOCK(any) | NAME ['(' {any} ')'] text

```

A statement or item starting with an unreserved name and ending in a `Block` is a macro call, unless it begins with `place assignop` (so `x = match a:` is an assignment, while `with_lock(mu):` or `unless ready:` is a macro call). The compiler also expands `name(args)` in expression, type, or statement position when `name` resolves to a macro.

Some forms look like a macro call and may be [function calls](#calls-without-parentheses): `name:` and `name(args):`, if no macro has that name, and so may `scope.on_exit:`. `ui.name(args):` always is one. The unexpanded tree shows the others as a `macrocall`.

**As a value**, a macro call stands wherever an expression can: `let config = table:`, `return html!:`, `db.query(sql"...")`. The value is the last expression that the macro returns. Its other arguments stand in parentheses; the free form (`unless x > 3:`) is for statements.

**Raw text** (1.7) is a macro call too: the macro gets the `text` node in place of the `Block`. The reader knows nothing about HTML or SQL, and what a statement in a hole means is up to the macro. `text!:` and `text"..."` need no macro: they give the text itself as a `Str`.

In block form, the last macro parameter receives the `Block`. For the remaining tokens on the header line:

* **0 other parameters:** Nothing else may appear before `:`.
* **1 other parameter:** Receives all tokens before `:` as a `Group` (e.g., `unless x > 3:` binds `cond` to `x > 3`).
* **2+ other parameters:** The line must hold a single `( )` containing one `Group` per parameter.

`macro list_of(first, ..rest):` takes any number of arguments. `rest` can only come last and holds the remaining arguments as `[Ast]`, possibly none. A `Block` is the last argument, so it ends up in `rest`.

#### Attributes

`@name`, `@name(args)` or `@name"raw text"` on a line before an item hands that item to a macro, which returns what takes its place:

```water
@json(rename: "camel")
struct User:
  @skip
  password: Str
  name: Str

macro json(options, item):
  ...
```

* **Arguments:** The attribute's arguments, or its raw text as one, then the item's `Group`. The macro returns one item or several.
* **Order:** From top to bottom, as outer macros run before inner ones. The next attribute gets the first item that the one above returned. `[choice]`
* **Members:** Attributes also stand before fields and functions in a struct. The struct's own attributes run first and see them in the tree, so `json` can read `@skip` and take it out. Those that remain are then macro calls that get the member and return members.
* **Generated methods** go into the struct: the macro returns the struct with one more `fn` in its `Block`. A method that a quote adds belongs to the struct under its plain name, because member names have no scope.

Three attributes are built in. Before a `test`, `@timeout(60.s)` says [how long it may take](tests.md#time-limit), and other attributes can stand above or below it. Before a `macro`, `@fmt` tells `water fmt` how to treat the blocks of its calls: `@fmt(raw)` moves a block as a whole and changes nothing inside, and `@fmt(align: "->")` puts the first `->` of neighbouring lines below each other. Raw text is always `raw`. The formatter looks for the macro in the file and in the modules that it imports, and formats as usual if it is not there.

`@fmt(with: tidy)` leaves the blocks to `tidy`, a function in the module of the macro:

```water
@fmt(with: clauses)
macro sql(query):
  quote:
    run($query)

# Each clause on a line of its own
fn clauses(block: Str) -> Str:
  block.replace(" from ", "\n  from ").replace(" where ", "\n  where ")
```

* It gets the block as text, without the indentation of the block and with its comments. `water fmt` formats the holes of raw text first, and indents the result.
* It may only move things. Code has to keep its tokens and comments. In raw text, only line breaks and the spaces at the start and end of lines may change. When it gets its own result, it has to give the same text again.
* It runs like a macro, but without any capabilities: no files, no network, and at most 10 seconds for a block, or 3 in an editor. An editor that may not run macros leaves such blocks alone.
* If it breaks a rule, crashes or takes too long, the block stays as it is, and `water fmt` prints a warning.

**`@keywords`** before a `macro` names the words that can start a line in the blocks of its calls. With words of its own, such a macro makes a small language, a DSL:

```water
@keywords(
  "say",  # One line, as it is.
  "shout",  # The same in capital letters.
)
macro talk(io, body):
  var out = []
  for line in body.groups():
    let text = line.at(1)
    out.push!(match line.at(0).text():
      "say":
        quote:
          $io.print($text)
      "shout":
        quote:
          $io.print($text.upper())
      _ -> Ast.error(line, "expected `say` or `shout`")
    )
  quote:
    $..out

fn main(io: cap Stdio):
  talk(io):
    say "hello"
    shout "hello"
```

* Editors suggest these words at the start of a line and color them like the keywords of Water. They stay ordinary names everywhere else.
* If a word has a line of its own, as above, a comment behind or above it is what editors say about the word.
* It changes nothing about what a program means. The macro itself decides what it takes, and says what is wrong. `routes` of `std.web` and `command` of `std.cli` have such words.

#### Quasiquoting & Splicing (`quote:`)

Inside `quote:`, code is written in normal Water surface syntax and evaluates to a reader tree (`Ast`):

* `$name` splices a single `Ast` node (`Atom`, `Group`, `Brackets`, or `Block`).
* `$(expr)` evaluates `expr` at macro-expansion time and splices the resulting `Ast`.
* `$..list` splices a slice of `Group`s (into a `Block` or bracket list) or a slice of nodes (into a `Group`).
* A spliced `Group` with multiple nodes behaves as if parenthesized, so `not $cond` negates the full condition without operator-precedence capture.
* When `$body` occupies a full line and holds a `Block`, its `Group`s are spliced in place.
* `$` outside `quote:` is an error (`G009`).

```water
macro unless(cond, body):
  quote:
    if not $cond:
      $body
```

#### Hygiene & Controlled Capture

Macros are **hygienic by default** using lexical scope sets (Racket-style):

* Identifiers introduced inside `quote:` resolve in the macro's definition scope and cannot capture, or be captured by, identifiers at the call site.
* To intentionally introduce a binding visible to the caller (e.g., an anaphoric macro or DSL variable), a macro constructs an identifier with the caller's lexical context via `Ast.ident(name, ctx: call_site)`. `call_site` is the only context there is; it cannot be a node.

#### Inspecting & Transforming Reader Trees (`std.ast`)

Macros are ordinary Water functions. Without an entry in `project.water` they have no capabilities, so they cannot touch `Fs` or `Net`, and a macro that finishes always gives the same result:

* **Execution model:** Macros compile and run at compile time as separate native processes.
* **Capabilities:** A macro can ask for some after its other parameters, `macro embed(path, fs: cap Fs):`. Calls do not mention them. The project has to allow them under `macros:` in `project.water`, and the limits there apply. Only `Fs` with `read`, and `Proc` with `exec`, are possible. Paths start at the folder of `project.water`.
* **Resource limit:** Macro processes are terminated if execution exceeds a timeout, 10 seconds by default. The build option `--macro-timeout=SECONDS` changes it, and `run`, `check` and `test` accept it too. The timeout is wall-clock time, so a heavy macro can fail on a slower machine.
* **Sandbox:** The operating system holds these processes to the same capabilities, so they have no network and see no files but what `project.water` allows. [permissions.md](permissions.md) has the details.

#### Macros That Know Types

If the last parameter is `f: Typed`, the macro is an attribute that runs after the item below it has been checked. Each part of the item that is a value then knows its type:

```water
macro checked(f: Typed):
  let last = f.block().at(f.block().len() - 1)
  let t = last.type() else:
    Ast.error(last, "this line has no value")
  let name = Ast.ident("many_" + f.at(1).text(), ctx: call_site)
  let one = f.at(1)
  quote:
    fn $name(n: Int) -> [$t]:
      var out = []
      for _ in 0..n:
        out.push!($one())
      out

@checked
fn half() -> F64:
  1.0 / 2.0
```

* Other parameters come before it, and take what stands behind the name: `macro proof(..about, f: Typed)` for `@proof(search)`. `..about` can be empty.
* `node.type()` is an `Ast?`: the type as code, which can go into a quote. It means the same type there, also if the module has no name for it.
* A name, a literal, a member and an operator have the type of the value that ends there. In `a.b(c) * d`, that is `a` at `a`, the result of the call at `(c)`, and the product at `*`. A line and an argument have the type of their whole value.
* There is no type (`None`) for everything else, such as a keyword or the name of a function, and for code that another macro has put there.
* The item stays as it is. What the macro gives is added to the module, so it can declare functions, structs, constants and tests. Everything else can use them, but not the item itself: that would need the type of something that needs the type.
* Attributes that change the item come before this one.
* In a generic function, the type of `x: T` is `T`.
* `Ast.resolve(name)` is an `Ast?`: the function, struct, error, `enum`, constant or type alias that a name in the item stands for, as it is written, also in another module. `When.Auto` gives all of `When`.
  Its values know their types too, so a macro can go on from there. `name` can be `other.thing`, `Range.size` for a function in a struct, or a type from
  `node.type()`. There is nothing (`None`) for a variable, for something that is built in, and for an item that another macro makes or changes.

`Ast.expand(node)` gives the tree after all macro calls in it are expanded, from the outside in, with the scopes and source positions they would get anyway. `node` can be an expression, statements or items.

* A name that is no macro stays as it is where a function call could stand. A block call that can only be a macro is the usual error.
* Macros that expand without end stop at a depth of 200, which counts from the outermost call in the program.
* The result can be returned: expanding it again changes nothing. Code in a `quote:` is not expanded before it is used.
* Expansion runs in the compiler, so it needs no capability. The time it takes counts for the time limit of the macros that run, not of the one that waits.

They pattern-match directly on the 4 reader node types:

```water
# Example: compile-time state machine macro
macro protocol(name, body):
  var out: [Ast] = []
  for state_group in body.groups():
    # Match `state Name: <transitions>`
    let state_name = state_group.at(1)
    let transitions = state_group.block()
    out.push!(quote:
      struct $(state_name):
        _private: ()
    )
    for tr in transitions.groups():
      out.push!(build_transition(state_name, tr))
  Ast.block(out)
```

#### Expansion Order & Error Reporting

* **Outside-in expansion:** Outer macros expand before inner macros, allowing an outer DSL macro (like `router` or `packet`) to inspect or rewrite its entire body before inner macros run.
* **Source span preservation:** Every `Ast` node spliced from a caller retains its original `file:line:col` span. Type errors inside macro-generated code point back to the caller's offending expression, with a secondary note showing the macro definition.
* **Macro-defined diagnostics:** Macros can emit custom compile errors anchored to any input node via `Ast.error(node, "duplicate route")`. With `at: n`, the error points at byte `n` of `node.text()`, such as a place inside a row of raw text.

#### Constants

A `const` can have any value that code without capabilities can compute. If functions compute it, they run once, while the program is compiled, and the result is a part of the program:

```water
const SQUARES = squares(1000)

fn squares(n: Int) -> [Int]:
  var out = []
  for i in 0..n:
    out.push!(i * i)
  out
```

* The value may use other constants, in any order. One that needs itself, also through a function, is an error (`E116`).
* A crash or an endless loop in such a function is a compile error at the constant (`E130`), also if nothing uses the constant.
* A value that a function computed cannot hold functions, capabilities, `SoA`, channels or addresses (`E131`).
* A constant of literals, constructors and operators starts no other program.
* `fields_of<T>()` lists the fields of a struct as `TypeInfo`, in any function, so one function can write, hash or compare structs of all types. It costs no time when the program runs.

---

### 2.9 Structured Concurrency (`cap Scope` and `Chan<T>`)

Starting concurrent work is an effect like any other, so it is a capability. There is no `async`, no `await` and no keyword for tasks.

#### Scopes and Tasks

```water
cap Scope:
  fn spawn(task: fn())
```

`Scope.default()` is the usual one. It is only allowed as the value of a `with`:

```water
fn fetch_all(urls: [Str], out: Chan<Str>):
  with scope = Scope.default()
  for url in urls:
    scope.spawn out.send(render(url))
```

* **Lifetime:** Leaving the block around the `with` waits until every task of the scope has finished, whether the block ends normally, through `return`, `break` or `continue`, or through `?`. A task never outlives its scope.
* **Signatures:** A function that starts tasks in its caller's scope takes `scope: cap Scope`, which can be auto-threaded. A function that binds `Scope.default()` itself needs no parameter, because all of its tasks end before it returns.
* **Captures:** A task is an ordinary function value. It gets its own copy of every variable it uses, `var` or not, so tasks never share a variable. Channels and locks are the way to share something (below).
* **Capabilities:** The function written directly behind `scope.spawn`, with or without parentheses, may use capabilities from outside, by name or through auto-threading. No other function value may (section 2.7), except the one in `scope.on_exit(...)`. The rules are below.
* **Results:** `spawn` gives a `Task` with the result, see [below](#results-of-tasks). What a task finds on its way travels through channels.
* **Threads:** Tasks are light, so a program can have many thousands. They share a few threads of the system, as many as there are cores. A task that waits for a channel, a connection or the clock makes room for others, and may go on in another thread. One that computes for long, or waits for a file or for C code, does not hold up the rest: another thread takes over.
* **Stack:** A task has 1 MiB for its calls. One that goes deeper stops the program. The 1 MiB is only an address range: the system gives memory to a stack when the task first uses it, in pages of 4 KiB on most Linux systems and 16 KiB on macOS. A task that waits therefore takes at least one page, and keeps every page that its deepest call has touched until it ends. The stack of a task that ended is used again by the next one. Up to 256 unused stacks stay ready, and the memory of the others goes back to the system within a few seconds. None of these numbers can be set.
* **`Scope.threads()`:** gives every task a thread of its own, with the stack that the system gives to threads. It stands in the same place as `Scope.default()`, and is for C libraries that insist on one thread, and for calls that go very deep.
* **Your own scheduler:** `sched.scope(s, workers)` from `std.sched` runs the tasks in an order that you decide, see [library.md](library.md#schedulers-stdsched).
* **Scopes in tasks:** `Scope.default()` inside a task uses the scheduler of that task.
* **Other handlers:** `Scope` can be handled like any capability. A handler whose `spawn` calls `task()` runs the tasks one after the other, which makes tests repeatable.

#### Results of Tasks

```water
fn prices(net: cap Net) -> Int | http.HttpErr:
  with scope = Scope.default(at_once: 2)
  let hotel = scope.spawn price("hotel")
  let flight = scope.spawn price("flight")
  let car = scope.spawn price("car")
  hotel.join()? + flight.join()? + car.join()?
```

* **`Task<T>`:** what `scope.spawn` gives if something uses its value. `T` is the type that the function gives, with its errors. Without a use, as in `scope.spawn work()` on a line of its own, there is no `Task` and nothing is kept.
* **`join()`** waits until the task has its result, and moves it out. So it can be called once, and a second call is an error (`E106`, `E107`). Tasks can be put into a list, passed on and returned.
* **Errors:** An error of a task is part of its result, and nothing happens by itself. `a.join()?` leaves the block, and the end of the scope waits for the other tasks, which run to their end. `scope.cancel()` in front of the `return` ends them early. A task whose result can be an error has to be used, as any such value (`E139`); `let _ = scope.spawn work()` ignores it.
* **No result:** A task that crashed inside a `catch`, or that `scope.cancel()` ended, has none. `join` crashes then, and says so.
* **`at_once: n`:** At most `n` tasks of the scope run at the same time. `Scope.default(at_once: n)` and `Scope.threads(at_once: n)` take it, and any `Int` from 1 works. `spawn` never waits: tasks above the limit start in the order of their `spawn` when others end. They have no stack until then.
* **Waiting for each other:** A task that waits in `join` for a task of the same scope lends its place to another one, so tasks can start tasks and join them with any limit. Every other wait keeps the place, such as one for a channel, or for a task of a scope inside. With a limit, a task must not wait in this way for one that has not started.
* **Other handlers:** A `Task` gets its result however the handler runs the function. If a handler does not run it at all, `join` crashes.

#### Capabilities in Tasks

```water
fn serve(jobs: [Job], io: cap Stdio):
  with scope = Scope.default()
  for job in jobs:
    scope.spawn io.print(run(job))
```

Two rules keep this safe. Both are checked at compile time, and both follow a capability through parameters, auto-threading, bundles, `with name = value` and other handlers:

* **No changing variables:** A task can use the system's capabilities, which work from several tasks at once, and handlers that use no `var`, `inout` parameter or arena from outside, not even to read it. A handler that uses such a handler is rejected too. To collect something from tasks, let the handler send it through a channel, or keep it in a [`Mutex`](#shared-values-cap-sync).
* **Lifetime:** A capability that a task uses must be bound before the task's scope, so that it is still there when the scope waits.

A function shows neither fact in its signature. If `fn work(log: cap Log)` uses `log` in a task, the error appears at the call that passes a handler with a changing variable, even if there are other functions in between. `[choice]`

The compiler has to see every call for this. It rejects a function whose capability parameter reaches a task if that function is used as a value, and it rejects capability parameters of function literals and of a capability's own operations in tasks.

A handler for `Scope` can only call the `task` it gets or pass it to another `spawn`. It cannot store it.

#### Cleanups

What a function opens is closed by the scope. `scope.on_exit(cleanup)` registers a function that runs when the block of the scope ends:

```water
struct Db:
  private raw: CPtr
  private ffi: cap Ffi.Unsafe
  private cleanup: Cleanup

  fn open(path: Str, ffi: cap Ffi.Unsafe, scope: cap Scope) -> Db | DbError:
    let raw = connect(path)?
    let cleanup = scope.on_exit:
      let _ = c.sqlite3_close(raw, ffi)
    Db(raw: raw, ffi: ffi, cleanup: cleanup)

  fn close(self: sink Self) -> () | DbError:
    return if not self.cleanup.cancel()
    check(c.sqlite3_close(self.raw, self.ffi))
```

* **When:** Cleanups run after all tasks of the scope have ended, the last one that was registered first. It does not matter how the block ends: normally, through `return`, `break` or `continue`, or through `?`. Tasks may register cleanups too, and so may cleanups.
* **After a crash** inside a `catch`, the cleanups of the scopes in it run (see [below](#crashes-and-catch)).
* **When the system stops the program** with `SIGTERM` or Ctrl-C, cleanups run, too (see [below](#when-the-system-stops-the-program)).
* **Not after a crash without a `catch`:** The program ends at once then, and no cleanup runs. The system closes files and connections, but a temporary folder stays.
* **`Cleanup`:** `on_exit` returns one. `cancel()` takes the function out of the scope again, and says whether it was still there. This is how `close` above works only once.
* **Lifetime:** A struct with a `Cleanup` belongs to the scope, so it cannot leave the block, and cannot go into a list or a `var` (error `E105`). After it was passed to a `sink` parameter, such as `self` of `close`, it cannot be used any more (`E107`). A function that only borrows it cannot pass it to a `sink` parameter.
* **Captures:** as in tasks. The function has its own copy of the variables, and a function literal written directly in `scope.on_exit(...)` may use capabilities that were bound before the scope. All cleanups of a scope run one after the other, so a handler that changes a variable is fine.
* **Errors:** Nobody is there to take an error, so the function has no result. `let _ = ` drops an error visibly.
* **Other handlers:** A handler for `Scope` only has `spawn`. Its cleanups run when the block around that `with` ends.

#### Channels

A `Chan<T>` is a bounded queue of values of type `T`:

```water
let ch = Chan.new<Int>(capacity: 8)
```

| Operation | Result | When it cannot go on at once |
| --- | --- | --- |
| `ch.send(val)` | `() \| ClosedErr` | waits while the buffer is full |
| `ch.recv()` | `T \| ClosedErr` | waits while the buffer is empty |
| `ch.try_send(val)` | `() \| FullErr \| ClosedErr` | returns `FullErr` |
| `ch.try_recv()` | `T \| EmptyErr \| ClosedErr` | returns `EmptyErr` |
| `ch.close()` | `()` | never waits |

* **Capacity:** It must be at least 1; otherwise creating the channel stops the program. The type argument can be left out where the expected type gives it: `let ch: Chan<Int> = Chan.new(8)`.
* **Order:** Values come out in the order in which they went in.
* **Closing:** Closing again does nothing. After it, `send` and `try_send` return `ClosedErr`, also in tasks that are already waiting. `recv` and `try_recv` first hand out the values still in the buffer, then return `ClosedErr`.
* **Ownership:** `send` takes its value like a `sink` parameter, and drops it if the channel is closed. `recv` gives the value to the receiver. `try_send` leaves the variable with the caller, so that it can be sent again after `FullErr`. `[choice]`
* **Shared handles:** Water's variables are otherwise independent of each other, but a `Chan<T>` is a handle: a copy refers to the same channel. That is why tasks can capture one, and why its operations need no `!`.
* **Memory:** The channel is freed with its last handle, together with the values nobody received. A circle is never freed: a channel with a message that holds the same channel, two channels that hold each other, or one with a function that captured it. The same goes for a `Mutex` or `RwLock` whose value holds the lock itself. Taking the value out, or `sync.set` with another one, breaks the circle.
* **Element types:** `T` cannot be `ClosedErr` or `EmptyErr`, or a union with one of them, because the result of `recv` would be ambiguous. Such an error can be sent inside a struct, such as `Some<T>`. Capabilities and arenas cannot be sent.

#### Shared Values (`cap Sync`)

A `Mutex<T>` or an `RwLock<T>` holds a value that several tasks use and change. `cap Sync` opens it for the time of one function:

```water
struct Issue:
  id: Int
  title: Str
  open: Bool = true

fn add(issues: RwLock<[Issue]>, title: Str, sync: cap Sync) -> Int:
  sync.write(issues, fn(all: inout [Issue]) -> Int:
    let id = all.len()
    all.push!(Issue(id: id, title: title))
    id
  )

fn title(issues: RwLock<[Issue]>, id: Int, sync: cap Sync) -> Str?:
  sync.read(issues, fn(all: [Issue]) -> Str?:
    (all.get(id)?).title
  )

fn main(io: cap Stdio, sync: cap Sync):
  let issues = RwLock<[Issue]>.new([])
  fill(issues)
  io.print("{sync.read(issues, all => all.len())} issues")

fn fill(issues: RwLock<[Issue]>, sync: cap Sync):
  with scope = Scope.default()
  for n in 0..10:
    scope.spawn:
      let _ = add(issues, "Issue {n}")
```

| Operation | For | The function gets | At the same time |
| --- | --- | --- | --- |
| `sync.lock(m, f)` | `Mutex<T>` | `T` or `inout T` | nobody else |
| `sync.read(m, f)` | `RwLock<T>` | `T`, which it cannot change | other `read`s |
| `sync.write(m, f)` | `RwLock<T>` | `T` or `inout T` | nobody else |
| `sync.set(m, value)` | both | | nobody else |

* **Making one:** `Mutex.new(value)` and `RwLock.new(value)` need no capability. Where the value does not show its type, the expected one does: `let names: Mutex<[Str]> = Mutex.new([])`, or `Mutex<[Str]>.new([])`.
* **Which one:** An `RwLock` is for values that are read much more often than changed, or for reads that take long. Otherwise a `Mutex` is simpler and a little faster.
* **Shared handles:** Both are handles, like a channel: a copy leads to the same value. So tasks can capture one, and a struct can hold one. The value is freed with the last handle.
* **Results:** What `f` returns is the result. It is a value of its own, so `sync.read(issues, all => all)` copies the whole list. The function itself gets the value without a copy, however large it is. Take out only what you need: a server makes the rows or the JSON of its answer inside of `read`. `f` cannot change variables from outside, so the result is the only way out.
* **Who may:** Only `main`, or a test, gives a `Sync`. A function without one cannot open a lock, but it can make one and pass it on. `sync.limit(read: true)` allows only `read`, and `sync.limit(write: true)` only the other three. There is no `Sync.default()`, and nobody can write a handler for `Sync` (`E105`).
* **No waiting inside:** `f` is an ordinary function value, so it cannot use capabilities. That makes a second lock inside of the first a compile error, and with it the usual way to a deadlock. So are printing, sleeping, files and connections. `send` and `recv` of a channel and a scope in `f` stop the program, because they could wait while everybody waits for the lock. `try_send` and `try_recv` are fine.
* **Two steps are two locks:** Between two calls, others may change the value. Look and change in the same `f`.
* **A crash in `lock` or `write`** that a [`catch`](#crashes-and-catch) stops leaves the value half changed, perhaps. So it breaks the lock: each use after it crashes too, with the place of the first crash, until `sync.set` puts in a new value. What the old one held in memory is never given back, also if the lock itself is freed, because nobody knows which parts of it are still whole.
* **A crash in `read`** breaks nothing, because `read` changes nothing. The lock is free again for the others.
* **Order:** Who asks first does not always go first: a task that finds the lock free takes it, even if others are waiting. Nobody waits forever: when the first one in line has waited for a millisecond, nobody else gets in before it. Only `write` lets more readers in for 3 milliseconds while it waits for readers, so that one long `read` does not hold up all others.
* **Cancellation:** A task that waits for a lock ends there after `scope.cancel()` or a signal. `f` itself always runs to its end, so this never breaks a lock.
* **Element types:** as in a channel, so no capabilities.
* **Numbers:** For a counter, `AtomicInt` is enough: `AtomicInt.new(0)` with `load`, `store`, `add` and others. It needs no `Sync`.

A channel fits better when values go from one task to another. A lock fits when many tasks look at the same data. When they look for long, let them take an `Arc` out of the lock:

#### Snapshots (`Arc<T>`)

An `Arc<T>` has a value that many can have at the same time without copying it. `Arc.new(value)` makes one, and `a.value` is the value:

```water
struct Issue:
  id: Int
  title: Str
struct Project:
  issues: [Issue]

# Takes a handle under the lock, and searches outside of it. No change waits for the search.
fn search(id: Int, word: Str, projects: RwLock<[Arc<Project>]>, sync: cap Sync) -> [Int]:
  let p = sync.read(projects) all => all[id]
  p.value.issues.filter(x => x.title.contains(word)).map x => x.id

# If a search still has this project, this copies the project, and the search goes on with the old one.
fn rename(id: Int, at: Int, title: Str, projects: RwLock<[Arc<Project>]>, sync: cap Sync):
  sync.write(projects, fn(all: inout [Arc<Project>]):
    all[id].value.issues[at].title = title
  )

fn main(io: cap Stdio, sync: cap Sync):
  let site = Project(issues: [Issue(id: 1, title: "slow search"), Issue(id: 2, title: "wrong color")])
  let projects = RwLock.new([Arc.new(site)])
  let before = sync.read(projects) all => all[0]
  rename(0, 1, "slow color", projects)
  io.print("{search(0, "slow", projects)}")  # [1, 2]
  io.print(before.value.issues[1].title)  # wrong color
```

* **A value like others:** Copying an `Arc` copies a handle, whatever is in it. It still behaves like every other value in Water: whoever changes theirs changes nobody else's. So it needs no `Sync` and no lock, and tasks, channels and structs can have one.
* **Changing it:** `a.value` is a place like a field, so `a.value.issues[1].title = "new"`, `a.value.issues.push!(x)` and `f(a.value!)` work if `a` is a `var` or `inout`. If others have the value, too, it is copied first, and only then. An `Arc` in a `let` cannot change (`E104`).
* **One `Arc` for each part, not for each item:** A change copies the part that it is in, if a snapshot has it, and the list of the handles. So a list with 50,000 issues in one `Arc` is slow to change, and so is a list of 50,000 `Arc`s with one issue each. Put what belongs together into one, such as a project with its issues, or a few hundred items.
* **What a copy costs:** `let old = a` in front of a change makes that change copy. Leave out copies that you do not need.
* **Comparing:** `a.is_same(b)` tells whether two are handles of one value, without looking at it. To compare what is in them, write `a.value == b.value`.
* **Memory:** The value is freed with the last handle. As long as a task has a snapshot, the old value stays, next to the new one.

#### Waiting and Cancellation

Leaving a scope waits for its tasks. `scope.cancel()` ends them, when their results are not needed any more:

```water
# The page, or None if it takes too long
fn quick_page(url: Str, limit: Duration, net: cap Net, clock: cap Clock) -> Str?:
  let found = Chan.new<Str?>(2)
  with scope = Scope.default()
  scope.spawn:
    let _ = found.send(page(url))
  scope.spawn:
    clock.sleep(limit)
    let _ = found.send(None)
  let first = found.recv() ?? None
  scope.cancel()  # the slower one is not needed any more
  first
```

* **Where a task ends:** at the next place where it may wait: a channel, a connection, a line of input, the clock or the end of a scope. It ends there even if it would not have to wait. Nothing has to be passed to it, and it needs no code for this. A task that computes goes on until then, and one that waits for a file, another program or C code until that is done. A lock counts as such a place, too. A task that has not begun does not start.
* **What ends with it:** all scopes inside the task, with their tasks. Their cleanups run, as after a crash, and can wait themselves, for example to say goodbye to a server. A `catch` in the task does not stop it.
* **The block goes on** after `cancel()`, which does not wait. The end of the block does, as always, and then the cleanups of the scope run. A wait in the block waits as usual, so do not wait for something that only the ended tasks would send.
* **After it**, `scope.spawn` starts nothing in this scope, and another `cancel()` does nothing. Only cleanups of the scope can start tasks again.
* **What stays:** What the tasks sent, wrote and changed outside before stays, as after a [crash](#crashes-and-catch).
* **Other schedulers:** It is the same in `Scope.threads()`, where a task that sleeps may notice up to 20 ms later, and in a scope of `std.sched`. A handler for `Scope` that you write yourself has no tasks of its own, so `cancel()` does nothing there.
* **Memory:** In a program that uses `cancel`, the tasks of a scope have [a heap of their own](details.md#how-catch-works), so that what they had can be given back. That is a few KiB more for each task that allocates.

Without `cancel()`, a scope that is left while one of its tasks waits on an open channel **never ends**. Closing the channel is the other way out. The task gets a `ClosedErr` then and can finish its work.

#### When the System Stops the Program

`SIGTERM`, which services and containers get when they have to stop, and Ctrl-C (`SIGINT`) end a program in this order:

1. `http.serve` takes no more connections and finishes the answers that are being made, for at most `finish` of [`http.Limits`](library.md#web-backends-stdweb), 8 seconds if you do not say otherwise.
2. All tasks end the next time they wait, as after `scope.cancel()`, and their cleanups run.
3. `http.serve` returns, and `main` goes on after it. It has one second for what is left to do before it ends in the same way. In a program without a running server, `main` ends together with the tasks.

```water
fn main(io: cap Stdio, net: cap Net) -> () | NetError:
  let db = open_db()
  with scope = Scope.default()
  scope.on_exit db.close()
  http.serve(net.listen("0.0.0.0", 8080)?, http.Limits(finish: 20.s))?
  io.print("all answers are out")
```

* **The exit code** is that of a program that the signal ended, which a shell shows as 143 for `SIGTERM` and 130 for Ctrl-C, also if `main` returns normally. An error or a number from `main` counts more.
* **At the latest** three seconds after step 3 the program ends, even if a task still computes or a cleanup still waits. A second signal ends it at once.
* **No cleanup, no server:** A program without an open cleanup or a running `http.serve` ends at once, as programs do.
* **An ignored signal** stays ignored: Water leaves it alone if whoever started the program ignored it.

#### Crashes and `catch`

A *crash* is what a mistake in the program leads to: `panic`, a failed `assert`, an index out of range, a number that does not fit. It ends the program, unless it happens inside a `catch`. Then it ends only what is inside.

```water
catch run(job) else(crash):
  log.error("job failed", why: crash.msg, at: crash.at)
  continue
```

With a `Block`, everything in it is inside:

```water
let total = catch:
  let data = load(path, fs)?
  add_up(data)
else(crash):
  0
```

* **Result:** `catch` gives a `T | Crash`, where `T` is the type of the expression or of the last line of the `Block`. `Crash` is an error like any other: `else(crash):`, `match`, `??` and `is` take it apart, and dropping it is an error (`E139`). `crash.msg` says what happened, and `crash.at` where: `shop.water:27:18`.
* **How far it reaches:** `catch` in front of an expression covers all of it, also the arguments and every call in `a.b(c()).d()`. It binds like the sign in `-x`, so `catch f(x) ?? 0` is `(catch f(x)) ?? 0`, and in `catch f(x)?` the `?` sees only the errors of `f`. `(catch f(x))?` passes on a `Crash`, too.
* **Two kinds of `else`:** On the line of the expression, it is the `else` of section 2.6, whose `Block` has to leave. After the `Block` of a `catch`, it is the other branch, as after an `if`: it can go on, and its last line is the value.
* **`return`, `break`, `continue` and `?`** in the `Block` leave it as they leave any other. That is no crash, and what they return is not caught.
* **Variables from outside** can be read inside, but not changed: no assignment, no `f(x!)` and no `x.f!()`. A crash could leave them half changed. The value of the `Block` is the way out. A `sink` parameter gets a copy, so `job` is still there after `catch run(job)`. For capabilities the same rule holds as in tasks: a handler that changes a variable from outside is rejected.
* **Tasks** that were started inside belong to the `catch`. If one of them crashes, everything inside ends. The other tasks end at the next place where they may wait, such as a channel, a connection or the clock. One that computes goes on until then, and one that waits for a file or for C code until that is done. `catch` goes on after all of them have ended. A task that was started in a scope from outside is not inside.
* **Cleanups:** Once the tasks of a scope have ended, its cleanups run, the last one that was registered first. If one of them crashes, the others still run, and the first crash is the result.
* **Nested:** A crash ends the innermost `catch` around it.
* **Memory** that was taken inside is given back, all at once.
* **A limit for the memory:** `catch.limit(max_bytes: 16.mb) f(x)`, or `catch.limit(max_bytes: 16.mb):` with a `Block`, crashes when the code inside has more than that at the same time. `crash.at` is the place of the `catch` then. What was freed does not count any more, so a loop can take any amount in total. It counts all values, arenas that begin inside, and everything of tasks and other `catch` inside. It does not count what channels and locks keep, mapped files, stacks, and values from outside. Memory is counted in steps of 16 KiB, so a limit below 100 KiB says little.
* **What stays:** What went out before the crash stays there: values in channels, files, and what was sent. A task that took a value out of a channel in order to put it back, and crashed before it did, leaves the others waiting. A cleanup can put a value there or close the channel. A crash while a function changes the value of a lock [breaks the lock](#shared-values-cap-sync).
* **What no `catch` stops:** a stack that is full, memory that is used up in the whole system, a crash in C code, a crash in a Water function that C called, and the lockdown. They end the program.

`catch` is for mistakes that should not take everything else along, such as one request of a server. What can go wrong in a correct program is an error in the result type.

#### Backends

* **Native:** A task is a stack of its own that the threads of the runtime switch to. A channel is a ring buffer with a lock and two lines of tasks, those that wait for room and those that wait for a value. The first one in a line goes first.

---

### 2.10 Grammar Errors

| Code | Meaning |
| --- | --- |
| `G001` | Expected a top-level item |
| `G002` | Expected an expression |
| `G003` | Expected a type |
| `G004` | Expected a pattern or match arm |
| `G005` | Unexpected token after a complete construct |
| `G006` | Expected an indented block |
| `G007` | Malformed parameter, field, or argument |
| `G008` | `else` without a matching `if` |
| `G009` | `$` outside `quote:` |
| `G010` | Operator cannot be chained, or comparisons in a row go in two directions |
| `G011` | Reserved word used as a name |
| `G012` | Expected a name |
| `G013` | Left side cannot be assigned to |
| `G014` | `f(&x)` and `&x.f()`, the old forms of `f(x!)` and `x.f!()` |
| `G015` | A limit that is not `name: "rule"`, a list of rules, or `name: true` |
| `G016` | `comptime`, which older versions had |
| `G017` | A pipe with something that is no step, with two `_`, or with something after a step |

Errors point at the first offending node. If a `Group` ends prematurely, the error points at the last node of the `Group`. A missing body (`G006`) or invalid arm (`G004`) points at the start of the `Group`.

---

## 3. Tests

Each file in `tests/syntax/reader` and `tests/syntax/grammar` holds test cases in the form:

```text
=== name of the case
source
--- tree
expected tree

```

Or for errors:

```text
=== name of the case
source
--- error R008 1:9

```

Whitespace in the expected tree is insignificant. In source blocks, `␉`, `␍`, `␀`, and `␄` represent tab, CR, NUL, and BOM. The final newline before `---` is not part of the source. Run with `water run tests/syntax/check.water`, a second implementation that is not part of the compiler.

Grammar test tree notation:

| Written as | Meaning |
| --- | --- |
| `(file item ...)` | Whole file |
| `(fn NAME [(generics T ...)] (params p ...) result (do s ...))` | Function (`result` is `()` when omitted) |
| `(capdecl NAME [(generics T ...)] (sigs ...))` | Capability declaration |
| `(capbundle NAME path ...)` | Capability bundle |
| `(with NAME path (fn ...) ...)` | Capability handler, bound for the rest of the block |
| `(NAME type)`, `(NAME (inout type))`, `(self)` | Parameters |
| `(let x (: T) e)` | Declaration (`(: T)` omitted when untyped) |
| `(call f a (: label b))` | Call |
| `(call (! (. x f)) a)` | Call that changes its receiver |
| `(call f (! a))` | Call that changes its argument |
| `(call f a (block (do s ...)))` | Call with a block or another call that runs later as its last argument |
| `(call f a (block (=> (x ...) (do e))))` | Call with a short function behind it, without parentheses |
| `(\|> x f a _)`, `(\|> x f)` | Pipe, with the place of `x` unless it is the first |
| `(=> (x ...) (do e))` | Short function |
| `(call f a _)`, `(call f (! _))` | Call with an open argument, which is a function |
| `(text "a" e ...)` | Text with values |
| `(inst F T ...)` | Type application |
| `(error NAME [(generics T ...)] member ...)` | Error type |
| `(let x (: T) e (else [err] (do s ...)))` | Declaration with an `else` |
| `(?? a b)`, `(is a T)` | Default value, type test |
| `(chain a (< b) (<= c))` | Comparisons in a row |
| `(all x xs c)`, `(any x xs (any y ys c))` | `all` and `any`, one for each name |
| `(union A B)`, `(slice T)`, `(cap P)`, `(fntype (T ...) R)` | Types |
| `(neg a)`, `(list a ...)`, `(list a (.. xs))`, `(index a i)`, `(index a (.. i))`, `(. a b)`, `(? a)` | Expressions |
| `(arm pattern [(when e)] body)` | Match arm |
| `(is T)`, `(bind x T)`, `(alt 1 2)`, `_` | Patterns |
| `(apart [whole] T a (: b pattern))` | Pattern that takes a struct apart (`[whole]` omitted without a name) |
| `(attribute NAME (parens ...))` | Attribute |
| `(macrocall name (group ...) (block ...))` | Unexpanded macro call |
| `(with NAME path value)`, `(with NAME value)` | `with` that binds an existing capability, with and without a type |

---

## 4. Choices

1. `#import` vs. `#` comments (`#` + letter/underscore is a directive; comments require a space).
2. Angle brackets as a fourth bracket shape (`Map<Str, Int>`; `a<b` without spaces is `R009`; integer `typearg` cannot be first).
3. Continuation lines must start with an operator atom.
4. Parameter modes follow the colon (`cfg: inout Config`).
5. Calls of mutating methods are marked with `!` (`items.push!(3)`), and so are changed arguments (`grow(name!)`).
6. Struct construction uses labeled calls (`Point(x: 1, y: 2)`), leaving `{ }` to macros and to holes in text.
7. Tasks are started with `scope.spawn work()`, where `scope: Scope`. `with scope = Scope.default()` waits for them at the end of its block.
8. Match arms use `pattern -> expr` or a block, and a bare name is a declared type or constant, never a binding.
9. Property tests use `test "name" (xs: [Int]):`.
10. Scoped capabilities (`cap` + `with`) are parameters, never ambient dynamic scope, so every signature shows its effects. A call may leave out trailing capabilities, which are then found by lexical scope (2.7). Call sites therefore do not always show them.
11. Bundle members are named by the capability's name in snake case (`HttpClient` is `svc.http_client`).
12. When a capability is threaded into a bundle parameter, an inner handler replaces that one member of an outer bundle.
13. `try_send` leaves the variable with the caller; `send` takes it.
14. `{{` and `}}` are the escape for braces in all text, raw or not.
15. A struct pattern binds fields by their names, and alternatives cannot bind.
16. Of several attributes, the next one gets the first item that the one above returned.
17. `error` types and `None` are failures wherever a union lists them, and nothing else is. `T?` is `T | None`, not a type of its own.
18. `??` binds between ranges and `|`.
19. A step of a pipe that is a method has a dot in front: `x |> .f()`.

**Not in the language:** tuples, multi-shot continuations, task cancellation, unbuffered channels, and non-ASCII identifiers.
