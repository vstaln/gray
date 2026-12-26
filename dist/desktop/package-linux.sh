#!/bin/sh
set -eu

gui=$1 gray=$2 out=$3 release=$4
root=$(cd "$(dirname "$0")/../.." && pwd)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

cp "$gui" "$stage/gray-gui"
cp "$gray" "$stage/gray"
chmod 755 "$stage/gray-gui" "$stage/gray"
strip "$stage/gray-gui"
cp "$root/dist/desktop/install.sh" "$root/dist/desktop/gray-gui.desktop" "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$stage/"
cp "$root/crates/gray-gui/assets/app-icon.png" "$stage/gray-gui.png"
echo "$release" > "$stage/release"
chmod 755 "$stage/install.sh"
tar -czf "$out" --owner=0 --group=0 -C "$stage" gray-gui gray install.sh gray-gui.desktop gray-gui.png release LICENSE THIRD_PARTY_NOTICES.md
