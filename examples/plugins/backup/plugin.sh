#!/bin/sh
here="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
sys="$(uname -s)"
case "$sys" in
MINGW* | MSYS* | CYGWIN*) rel="x86_64-pc-windows-msvc/gray-backup.exe" ;;
Darwin*)
    case "$(uname -m)" in
    arm64) rel="aarch64-apple-darwin/gray-backup" ;;
    *) rel="x86_64-apple-darwin/gray-backup" ;;
    esac ;;
*)
    case "$(uname -m)" in
    aarch64 | arm64) rel="aarch64-unknown-linux-musl/gray-backup" ;;
    *) rel="x86_64-unknown-linux-musl/gray-backup" ;;
    esac ;;
esac
if [ -x "$here/$rel" ]; then exec "$here/$rel" "$@"; fi
for cand in "$here/target/release/gray-backup.exe" "$here/target/release/gray-backup" "$here/target/debug/gray-backup.exe" "$here/target/debug/gray-backup"; do
    if [ -x "$cand" ]; then exec "$cand" "$@"; fi
done
echo "gray-backup binary not found in $here" >&2
exit 1
