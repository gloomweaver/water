#!/bin/sh
# Builds the Water compiler: the last release builds compiler/, and the result builds it again. So the one in
# target/bootstrap/water was made by the current code, and compiler/ can only use what the last release understands, or what
# bootstrap.sed turns into that.
#
#   --backend   builds what is in Rust with cargo, even if the release has it from the same source
set -eu
version=0.4.0
sums="
57509bdc3abfc12f3b2a01eb760c4939b540c2fa1fd338a8af972679aed0fb39  linux-arm64
4b3faae56c6e35280803698ac2788ada85fb2174c39716d0ca51455d931c4d1c  linux-x86-64
e5b9c7066fcf4cf84c206115d2454c65c8ea0c9dd9530998d0802bf6de9cd8eb  macos-arm64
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
  for part in cranelift jit; do cargo build --quiet --release --locked --manifest-path backend/$part/Cargo.toml --target-dir target; done
  cp target/release/water-cranelift target/release/libwater_jit.a "$out/"
  strip -S "$out/libwater_jit.a"
fi
export WATER_CRANELIFT="$PWD/$out/water-cranelift"

# The library and the runtime become part of the compiler.
"$release/water" run compiler/embed.water
# In the words of 0.4.0. The next release will not need this.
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
