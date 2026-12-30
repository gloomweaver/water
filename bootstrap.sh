#!/bin/sh
# Builds the Water compiler: the last release builds compiler/, and the result builds it again. So the one in
# target/bootstrap/water was made by the current code, and compiler/ can only use what the last release understands.
#
#   --backend   builds what is in Rust with cargo, even if the release has it from the same source
set -eu
version=0.2.0
sums="
698849873a28025e19a8256ffde413984979f8f27e98301ccc7fc3b47bab08d4  linux-arm64
85a51d6d94037b1a9e0feb67e07cf8a49b7fdc9b3457877223b467f906279fa6  linux-x86-64
0629e47a92e8a309ad72f449a0c38a768a97489f138375574d5fb946f9d84180  macos-arm64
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
# Quick to make, and only used once
"$release/water" build compiler/main.water -o "$out/first"
"$out/first" build --release compiler/main.water -o "$out/water"
rm "$out/first"
# The other half of programs that use `eval`
./backend/worker.sh "$out/water" "$out"
echo "built $out/water"
