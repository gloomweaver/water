#!/bin/sh
# A checksum of the source of the Cranelift backend and the JIT
set -eu
cd "$(dirname "$0")"
cat cranelift/Cargo.toml cranelift/Cargo.lock cranelift/src/*.rs jit/Cargo.toml jit/Cargo.lock jit/src/*.rs | cksum
