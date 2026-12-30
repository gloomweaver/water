#!/bin/sh
# Builds the Water compiler with itself, in steps, and tests the result:
#   seed-2   the last version whose source the compiler in Rust can read, as a commit in git. Rust builds the compiler in src/,
#            and that one builds the seed's compiler/.
#   seed-3   the last version whose source seed-2 can read. It knows optional types, `error`, `??`, `is` and `let ... else`.
#   seed-4   the last version whose source seed-3 can read. It finds out by itself what `[]` and `Map()` hold.
#   seed-5   the last version whose source seed-4 can read. It knows `return x if c`, and calls that read what they change.
#   stage 1  compiler/ built by seed-5
#   stage 2  compiler/ built by stage 1
#   stage 3  compiler/ built by stage 2, which has to be the same file as stage 2
# The result is target/bootstrap/water. The seeds stay there too, so that they are built only once. `--no-test` leaves out the tests.
set -eu
cd "$(dirname "$0")"
out=target/bootstrap
mkdir -p "$out"

cargo build --quiet --release --locked --manifest-path backend/cranelift/Cargo.toml --target-dir target
cp target/release/water-cranelift "$out/"
export WATER_CRANELIFT="$PWD/$out/water-cranelift"

# Builds the compiler of a commit with the one before it, or with the one in Rust.
seed() { # name, commit, compiler or nothing
  if [ ! -x "$out/$1" ]; then
    echo "$1"
    from="$out/from"
    rm -rf "$from"
    mkdir "$from"
    git archive "$2" | tar -xf - -C "$from"
    (
      if [ -n "$3" ]; then
        by="$PWD/$3"
        cd "$from"
      else
        cd "$from"
        CARGO_TARGET_DIR=target cargo build --quiet --release
        by="$PWD/target/release/water"
      fi
      "$by" run compiler/embed.water
      "$by" build --release compiler/main.water -o seed
    )
    mv "$from/seed" "$out/$1"
    rm -rf "$from"
  fi
}
seed seed-2 a255df046fa3d97bb5a9af799bf1529659760ae9 ""
seed seed-3 e3aed9b1297513f26ce35afff3ca7fcbce6b7447 "$out/seed-2"
seed seed-4 0dba8b38a506eb4f683fb2b14327b4e5186c7259 "$out/seed-3"
seed seed-5 aecf196845ffac6a9b82613521742a7634495972 "$out/seed-4"
seed="$out/seed-5"

build() { # number, compiler
  echo "stage $1"
  "$2" ir compiler/main.water > "$out/stage$1.ir"
  # On macOS a program contains its own name, so each stage gets the same one first.
  "$2" build --release compiler/main.water -o "$out/stage"
  mv "$out/stage" "$out/stage$1"
}
# The library and the runtime become part of the compiler.
"$seed" run compiler/embed.water
build 1 "$seed"
build 2 "$out/stage1"
build 3 "$out/stage2"

# Stages 1 and 2 are the same compiler, made by different ones. So they must write the same IR and build the same program.
cmp "$out/stage2.ir" "$out/stage3.ir"
cmp "$out/stage2" "$out/stage3" || { cmp -l "$out/stage2" "$out/stage3" | head -100; exit 1; }
echo "stages 2 and 3 are identical"

if [ "${1:-}" != "--no-test" ]; then
  WATER_BIN="$out/stage2" "$out/stage2" run tests/all.water
fi
mv "$out/stage2" "$out/water"
rm "$out/stage1" "$out/stage3" "$out"/stage?.ir
echo "built $out/water"
