#!/bin/sh
# Builds the Water compiler with itself, in three stages, and tests the result:
#   stage 0  the compiler in Rust, from src/
#   stage 1  compiler/ built by stage 0
#   stage 2  compiler/ built by stage 1
#   stage 3  compiler/ built by stage 2, which has to be the same file as stage 2
# The result is target/bootstrap/water. `--no-test` leaves out the test suite.
set -eu
cd "$(dirname "$0")"
out=target/bootstrap
stage0=target/release/water
mkdir -p "$out"

echo "stage 0"
cargo build --quiet --release --workspace
cp target/release/water-cranelift "$out/"
export WATER_CRANELIFT="$PWD/$out/water-cranelift"
# The library and the runtime become part of the compiler.
"$stage0" run compiler/embed.water

build() { # number, compiler
  echo "stage $1"
  "$2" ir compiler/main.water > "$out/stage$1.ir"
  "$2" build --release compiler/main.water -o "$out/stage$1"
}
build 1 "$stage0"
build 2 "$out/stage1"
build 3 "$out/stage2"

# Each stage reads the same source, so all of them must write the same IR, and the last two must be the same program.
cmp "$out/stage1.ir" "$out/stage2.ir"
cmp "$out/stage2.ir" "$out/stage3.ir"
cmp "$out/stage2" "$out/stage3"
echo "stages 2 and 3 are identical"

if [ "${1:-}" != "--no-test" ]; then
  WATER_BIN="$PWD/$out/stage2" cargo test --quiet --release
fi
mv "$out/stage2" "$out/water"
rm "$out/stage1" "$out/stage3" "$out"/stage?.ir
echo "built $out/water"
