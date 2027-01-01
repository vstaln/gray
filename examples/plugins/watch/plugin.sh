#!/bin/sh
here="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
sys="$(uname -s)"
case "$sys" in
MINGW* | MSYS* | CYGWIN*) rel="x86_64-pc-windows-msvc/gray-watch.exe" ;;
Darwin*)
    case "$(uname -m)" in
    arm64) rel="aarch64-apple-darwin/gray-watch" ;;
    *) rel="x86_64-apple-darwin/gray-watch" ;;
    esac ;;
*)
    case "$(uname -m)" in
    aarch64 | arm64) rel="aarch64-unknown-linux-musl/gray-watch" ;;
    *) rel="x86_64-unknown-linux-musl/gray-watch" ;;
    esac ;;
esac
if [ -x "$here/$rel" ]; then exec "$here/$rel" "$@"; fi
for cand in "$here/target/release/gray-watch.exe" "$here/target/release/gray-watch" "$here/target/debug/gray-watch.exe" "$here/target/debug/gray-watch"; do
    if [ -x "$cand" ]; then exec "$cand" "$@"; fi
done
echo "gray-watch binary not found in $here" >&2
exit 1
