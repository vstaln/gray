#!/bin/sh
here="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
sys="$(uname -s)"
case "$sys" in
MINGW* | MSYS* | CYGWIN*) rel="x86_64-pc-windows-msvc/gray-mail.exe" ;;
Darwin*)
    case "$(uname -m)" in
    arm64) rel="aarch64-apple-darwin/gray-mail" ;;
    *) rel="x86_64-apple-darwin/gray-mail" ;;
    esac ;;
*)
    case "$(uname -m)" in
    aarch64 | arm64) rel="aarch64-unknown-linux-musl/gray-mail" ;;
    *) rel="x86_64-unknown-linux-musl/gray-mail" ;;
    esac ;;
esac
if [ -x "$here/$rel" ]; then exec "$here/$rel" "$@"; fi
for cand in "$here/target/release/gray-mail.exe" "$here/target/release/gray-mail" "$here/target/debug/gray-mail.exe" "$here/target/debug/gray-mail"; do
    if [ -x "$cand" ]; then exec "$cand" "$@"; fi
done
echo "gray-mail binary not found in $here" >&2
exit 1
