#!/bin/sh
here="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
sys="$(uname -s)"
case "$sys" in
MINGW* | MSYS* | CYGWIN*) rel="x86_64-pc-windows-msvc/gray-mybrowser.exe" ;;
Darwin*)
    case "$(uname -m)" in
    arm64) rel="aarch64-apple-darwin/gray-mybrowser" ;;
    *) rel="x86_64-apple-darwin/gray-mybrowser" ;;
    esac ;;
*)
    case "$(uname -m)" in
    aarch64 | arm64) rel="aarch64-unknown-linux-musl/gray-mybrowser" ;;
    *) rel="x86_64-unknown-linux-musl/gray-mybrowser" ;;
    esac ;;
esac
if [ -x "$here/$rel" ]; then exec "$here/$rel" "$@"; fi
for cand in "$here/target/release/gray-mybrowser.exe" "$here/target/release/gray-mybrowser" "$here/target/debug/gray-mybrowser.exe" "$here/target/debug/gray-mybrowser"; do
    if [ -x "$cand" ]; then exec "$cand" "$@"; fi
done
echo "gray-mybrowser binary not found in $here" >&2
exit 1
