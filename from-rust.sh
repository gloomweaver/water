#!/bin/sh
# Builds the compiler from the first one, which was written in Rust, without using any released program:
#   seed-1   the compiler in Rust, in the src/ of commit 15a496b
#   seed-2   the last version whose source seed-1 can read. The compiler in Water starts here.
#   seed-3   the last version whose source seed-2 can read. It knows optional types, `error`, `??`, `is` and `let ... else`.
#   seed-4   the last version whose source seed-3 can read. It finds out by itself what `[]` and `Map()` hold.
#   seed-5   the last version whose source seed-4 can read. It knows `return x if c`, and calls that read what they change.
#   then one step for each release that the next one needed
# The last one is target/bootstrap/from-rust. Then it builds the current compiler with it and with the last release, and both
# have to be the same file. So the release does what its source says.
#
# It needs git with the whole history, and Rust.
set -eu
cd "$(dirname "$0")"
out=target/bootstrap
mkdir -p "$out"
./bootstrap.sh --no-test
mv "$out/water" "$out/by-release"
export WATER_CRANELIFT="$PWD/$out/water-cranelift"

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
      [ ! -e compiler/embed.water ] || "$by" run compiler/embed.water
      "$by" build --release compiler/main.water -o seed
    )
    mv "$from/seed" "$out/$1"
    rm -rf "$from"
  fi
}
seed seed-2 15a496b3cc86c348eb3fe2143d5638fc9803169e ""
seed seed-3 d796ed2926b74ded0eb859c970ccee6ac41730b0 "$out/seed-2"
seed seed-4 f5f1187ba00aac820405a3fc58633acf405e5a4d "$out/seed-3"
seed seed-5 96a2cf75a1c0779ad3e052d762779b61c424b58b "$out/seed-4"
cp "$out/seed-5" "$out/from-rust"

./bootstrap.sh --no-test --seed "$out/from-rust"
cmp "$out/water" "$out/by-release"
rm "$out/by-release"
echo "the compiler that starts from Rust and the one that starts from the release are identical"
