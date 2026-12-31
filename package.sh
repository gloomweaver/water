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
cp "$from/water" "$from/water-cranelift" "$from/libwater_jit.a" "$from/libwater_eval.a" LICENSE README.md CHANGELOG.md SECURITY.md "$to/$name/"
# The licenses of the packages in the backend. The list has to fit the versions that are used.
sed -n 's/^\([a-z0-9_-]*\) \([0-9.]*\) (.*/\1 \2/p' backend/licenses.txt | while read -r package number; do
  grep -A 1 -Fx "name = \"$package\"" backend/jit/Cargo.lock | grep -Fxq "version = \"$number\"" ||
    { echo "backend/licenses.txt is old: $package $number. Run backend/licenses.water" >&2; exit 1; }
done
cp backend/licenses.txt "$to/$name/"
# The runtime and the library are inside the compiler, which puts them into programs.
cp std/LICENSE "$to/$name/LICENSE-MIT-0"
# Which source the Cranelift backend and the JIT come from. `bootstrap.sh` builds it again if that has changed.
./backend/id.sh > "$to/$name/backend.id"
tar -czf "$to/$name.tar.gz" -C "$to" "$name"
rm -r "${to:?}/$name"
echo "$name.tar.gz"
