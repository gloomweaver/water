#!/bin/sh
# Builds the Water compiler with itself, in steps, and tests the result:
#   seed     the compiler of the last release. It is downloaded, and has to have the checksum in bootstrap.sums.
#   stage 1  compiler/ built by the seed
#   stage 2  compiler/ built by stage 1
#   stage 3  compiler/ built by stage 2, which has to be the same file as stage 2
# So compiler/ can only use what the last release understands. The result is target/bootstrap/water.
#
#   --no-test         leaves out the tests
#   --seed COMPILER   starts from this compiler instead of the release, for example the one that from-rust.sh makes
#   --backend         builds the Cranelift backend with cargo, even if the one in the release has the same source
set -eu
cd "$(dirname "$0")"
out=target/bootstrap
mkdir -p "$out"
test=yes
seed=
backend=
while [ $# -gt 0 ]; do
  case "$1" in
    --no-test) test= ;;
    --seed) seed=$2; shift ;;
    --backend) backend=yes ;;
    *) echo "unknown option $1" >&2; exit 1 ;;
  esac
  shift
done

release=
if [ -z "$seed" ] || [ -z "$backend" ]; then
  platform=$(./platform.sh)
  line=$(grep -- "-$platform.tar.gz\$" bootstrap.sums) || { echo "no release for $platform; see from-rust.sh" >&2; exit 1; }
  archive=${line#*  }
  name=${archive%.tar.gz}
  version=${name#water-}
  version=${version%-"$platform"}
  release="$out/$name"
  if [ ! -d "$release" ]; then
    echo "downloading $archive"
    curl -fsSL --retry 5 -o "$out/$archive" "https://github.com/gloomweaver/water/releases/download/v$version/$archive"
    if command -v sha256sum >/dev/null; then sum=$(sha256sum "$out/$archive"); else sum=$(shasum -a 256 "$out/$archive"); fi
    if [ "${sum%% *}" != "${line%% *}" ]; then
      rm "$out/$archive"
      echo "$archive does not have the checksum in bootstrap.sums" >&2
      exit 1
    fi
    tar -xzf "$out/$archive" -C "$out"
    rm "$out/$archive"
  fi
  [ -n "$seed" ] || seed="$release/water"
fi

if [ -z "$backend" ] && [ "$(cat "$release/backend.id")" = "$(./backend/id.sh)" ]; then
  cp "$release/water-cranelift" "$out/"
else
  cargo build --quiet --release --locked --manifest-path backend/cranelift/Cargo.toml --target-dir target
  cp target/release/water-cranelift "$out/"
fi
export WATER_CRANELIFT="$PWD/$out/water-cranelift"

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
cmp "$out/stage2" "$out/stage3"
echo "stages 2 and 3 are identical"

if [ -n "$test" ]; then
  WATER_BIN="$out/stage2" "$out/stage2" run tests/all.water
fi
mv "$out/stage2" "$out/water"
rm "$out/stage1" "$out/stage3" "$out"/stage?.ir
echo "built $out/water"
