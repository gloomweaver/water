#!/bin/sh
# A checksum of the source of the Cranelift backend
set -eu
cd "$(dirname "$0")/cranelift"
cat Cargo.toml Cargo.lock src/main.rs src/water.rs | cksum
