#!/bin/sh
# Builds the Water compiler with itself, in steps, and tests the result:
#   seed     the last version whose source the compiler in Rust can read, tagged in git. Rust builds the compiler in src/,
#            and that one builds the seed's compiler/.
#   stage 1  compiler/ built by the seed
#   stage 2  compiler/ built by stage 1
#   stage 3  compiler/ built by stage 2, which has to be the same file as stage 2
# The result is target/bootstrap/water. The seed stays there too, so that it is built only once. `--no-test` leaves out the tests.
set -eu
cd "$(dirname "$0")"
tag=seed-2
out=target/bootstrap
seed="$out/$tag"
mkdir -p "$out"

cargo build --quiet --release --workspace
cp target/release/water-cranelift "$out/"
export WATER_CRANELIFT="$PWD/$out/water-cranelift"

if [ ! -x "$seed" ]; then
  echo "seed"
  from="$out/from"
  rm -rf "$from"
  mkdir "$from"
  git archive "$tag" | tar -xf - -C "$from"
  (
    cd "$from"
    CARGO_TARGET_DIR=target cargo build --quiet --release
    target/release/water run compiler/embed.water
    target/release/water build --release compiler/main.water -o seed
  )
  mv "$from/seed" "$seed"
  rm -rf "$from"
fi

build() { # number, compiler
  echo "stage $1"
  "$2" ir compiler/main.water > "$out/stage$1.ir"
  "$2" build --release compiler/main.water -o "$out/stage$1"
}
# The library and the runtime become part of the compiler.
"$seed" run compiler/embed.water
build 1 "$seed"
build 2 "$out/stage1"
build 3 "$out/stage2"

# Stages 1 and 2 are the same compiler, made by different ones. So they must write the same IR and build the same program.
cmp "$out/stage2.ir" "$out/stage3.ir"
cmp "$out/stage2" "$out/stage3"
echo "stages 2 and 3 are identical"

if [ "${1:-}" != "--no-test" ]; then
  WATER_BIN="$PWD/$out/stage2" cargo test --quiet --release
fi
mv "$out/stage2" "$out/water"
rm "$out/stage1" "$out/stage3" "$out"/stage?.ir
echo "built $out/water"
