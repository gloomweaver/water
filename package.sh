#!/bin/sh
# Packs target/bootstrap/ into one archive for this kind of machine: package.sh FOLDER
# It prints the name of the archive.
set -eu
to=$1
cd "$(dirname "$0")"
from=target/bootstrap
version=$("$from/water" --version | cut -d ' ' -f 2)
name="water-$version-$(./platform.sh)"
mkdir -p "$to/$name"
cp "$from/water" "$from/water-cranelift" "$from/libwater_jit.a" "$from/libwater_eval.a" README.md CHANGELOG.md SECURITY.md "$to/$name/"
# Which source the Cranelift backend and the JIT come from. `bootstrap.sh` builds it again if that has changed.
./backend/id.sh > "$to/$name/backend.id"
tar -czf "$to/$name.tar.gz" -C "$to" "$name"
rm -r "${to:?}/$name"
echo "$name.tar.gz"
