#!/bin/sh
# Builds the water-cranelift that comes with Water. It writes object files, and runs code in memory for `water i`. So it has the runtime
# with all its parts, and Cranelift only once.
#   backend/run.sh FOLDER    FOLDER has libwater_run.a, and gets the program
set -eu
out=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cc=${CC:-cc}
cat runtime/rt.c runtime/run.c > "$tmp/run.c"
for part in tls box eval; do "$cc" -O2 -c -o "$tmp/$part.o" "runtime/$part.c" & done
"$cc" -O2 -c -o "$tmp/run.o" "$tmp/run.c"
wait
# The code in memory finds the runtime by its names.
case "$(uname)" in Darwin) names=-Wl,-export_dynamic ;; *) names="-rdynamic -Wl,--no-as-needed" ;; esac
"$cc" $names -o "$out/water-cranelift-new" "$tmp/run.o" "$tmp/tls.o" "$tmp/box.o" "$tmp/eval.o" "$out/libwater_run.a" -lpthread -lm -ldl
case "$(uname)" in Darwin) strip -x "$out/water-cranelift-new" ;; *) strip "$out/water-cranelift-new" ;; esac
mv "$out/water-cranelift-new" "$out/water-cranelift"
