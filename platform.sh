#!/bin/sh
# The name of this kind of machine in the names of the archives, such as linux-arm64
set -eu
case "$(uname -s)" in
  Linux) os=linux ;;
  Darwin) os=macos ;;
  *) echo "there is no Water for $(uname -s)" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  aarch64 | arm64) cpu=arm64 ;;
  x86_64) cpu=x86-64 ;;
  *) echo "there is no Water for $(uname -m)" >&2; exit 1 ;;
esac
echo "$os-$cpu"
