#!/bin/sh
# Builds libwater_eval.a: what a program with `eval` carries besides the JIT, which is libwater_jit.a. It holds the front half of the
# compiler, the process that runs the code, and a runtime of its own, whose names begin with `rtw_`.
#   backend/worker.sh WATER FOLDER    FOLDER has water-cranelift, and gets the library
set -eu
water=$(realpath "$1")
out=$(realpath "$2")
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cc=${CC:-cc}
"$water" ir --internal --no-lockdown compiler/worker.water > "$tmp/worker.ir"
"$out/water-cranelift" --inner "$tmp/worker.ir" "$tmp/worker.o" &
cat runtime/rt.c runtime/worker.c > "$tmp/both.c"
"$cc" -DWORKER -E -P "$tmp/both.c" | grep -o '[A-Za-z0-9_]*' | grep '^rt_' | sort -u | sed 's/^rt_\(.*\)/#define rt_\1 rtw_\1/' > "$tmp/runtime.c"
cat "$tmp/both.c" >> "$tmp/runtime.c"
"$cc" -O2 -DWORKER -c -o "$tmp/runtime.o" "$tmp/runtime.c"
wait $!
rm -f "$out/libwater_eval.a"
ar rc "$out/libwater_eval.a" "$tmp/worker.o" "$tmp/runtime.o"
ranlib "$out/libwater_eval.a"
