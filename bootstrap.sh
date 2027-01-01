#!/bin/sh
# Builds the Water compiler: the last release builds compiler/, and the result builds it again. So the one in
# target/bootstrap/water was made by the current code, and compiler/ can only use what the last release understands, or what
# bootstrap.sed turns into that.
#
#   --backend   builds what is in Rust with cargo, even if the release has it from the same source
set -eu
version=0.7.1
sums="
f339501f000b7214a7f46d98b2fafa08b83e718fcc56cfc701f781d23fc0a4d2  linux-arm64
b817c2e14081cb7de9a523b0728046f14d18e556a791fa1a27eb2917fb395463  linux-x86-64
815464cb38551f600d768f0b8734ad1749e8ef388d67503f9b512884e84cb104  macos-arm64
"
cd "$(dirname "$0")"
backend=
case "$*" in
  "") ;;
  --backend) backend=yes ;;
  *) echo "usage: ./bootstrap.sh [--backend]" >&2; exit 1 ;;
esac
need() { # program, what it is for
  command -v "$1" >/dev/null || { echo "bootstrap.sh needs \`$1\` $2" >&2; exit 1; }
}
need "${CC:-cc}" "to link programs"
out=target/bootstrap
mkdir -p "$out"

platform=$(./platform.sh)
want=$(echo "$sums" | sed -n "s/  $platform\$//p")
[ -n "$want" ] || { echo "there is no release for $platform" >&2; exit 1; }
name=water-$version-$platform
release=$out/$name
if [ ! -d "$release" ]; then
  need curl "to download the last release"
  echo "downloading $name"
  curl -fsSL --retry 5 -o "$release.tar.gz" "https://github.com/gloomweaver/water/releases/download/v$version/$name.tar.gz"
  if command -v sha256sum >/dev/null; then sum=$(sha256sum "$release.tar.gz"); else sum=$(shasum -a 256 "$release.tar.gz"); fi
  if [ "${sum%% *}" != "$want" ]; then
    rm "$release.tar.gz"
    echo "$name.tar.gz does not have the checksum in bootstrap.sh" >&2
    exit 1
  fi
  tar -xzf "$release.tar.gz" -C "$out"
  rm "$release.tar.gz"
fi

if [ -z "$backend" ] && [ "$(cat "$release/backend.id")" = "$(./backend/id.sh)" ]; then
  cp "$release/water-cranelift" "$release/libwater_jit.a" "$out/"
else
  need cargo "to build what is in backend/"
  # Only as this kind of library is the JIT optimized as a whole.
  for part in jit run; do cargo rustc --quiet --release --locked --lib --crate-type staticlib --manifest-path backend/$part/Cargo.toml --target-dir target; done
  cp target/release/libwater_jit.a target/release/libwater_run.a "$out/"
  ./backend/run.sh "$out"
  rm "$out/libwater_run.a"
  strip -S "$out/libwater_jit.a"
fi
export WATER_CRANELIFT="$PWD/$out/water-cranelift"

# The library and the runtime become part of the compiler.
"$release/water" run compiler/embed.water
# In the words of the release
rm -rf "$out/source"
mkdir "$out/source"
for f in compiler/*.water; do sed -E -f bootstrap.sed "$f" >"$out/source/${f#compiler/}"; done
# The library in it is for the new compiler, so it stays as it is.
cp compiler/files.water "$out/source/"
# Quick to make, and only used once
"$release/water" build "$out/source/main.water" -o "$out/first"
rm -r "$out/source"
"$out/first" build --release compiler/main.water -o "$out/water"
rm "$out/first"
# The other half of programs that use `eval`
./backend/worker.sh "$out/water" "$out"
echo "built $out/water"
