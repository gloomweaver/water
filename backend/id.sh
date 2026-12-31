#!/bin/sh
# A checksum of the source of the Cranelift backend and the JIT, and of the runtime that `water-cranelift` has for code in memory
set -eu
cd "$(dirname "$0")"
# The license does not change what is built.
{ grep -v "^license" cranelift/Cargo.toml; cat cranelift/Cargo.lock cranelift/src/*.rs; grep -v "^license" jit/Cargo.toml; cat jit/Cargo.lock jit/src/*.rs; grep -v "^license" run/Cargo.toml; cat run/Cargo.lock run/src/*.rs run.sh ../runtime/rt.c ../runtime/run.c ../runtime/tls.c ../runtime/box.c ../runtime/eval.c; } | cksum
