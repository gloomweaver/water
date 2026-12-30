#!/bin/sh
# Builds QBE for the tests, from the release that this checksum names, and puts it into /usr/local/bin.
set -eu
dir=$(mktemp -d)
cd "$dir"
curl -fsSL --retry 5 -O https://c9x.me/compile/release/qbe-1.2.tar.xz
echo "a6d50eb952525a234bf76ba151861f73b7a382ac952d985f2b9af1df5368225d  qbe-1.2.tar.xz" | shasum -a 256 -c
tar -xf qbe-1.2.tar.xz
make -C qbe-1.2 >/dev/null
sudo mkdir -p /usr/local/bin
sudo cp qbe-1.2/qbe /usr/local/bin/
