#!/bin/sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
lib=$HOME/.local/lib/gray-gui
bin=$HOME/.local/bin
entry=$data/applications/gray-gui.desktop
icon=$data/icons/hicolor/512x512/apps/gray-gui.png

case ${1:-} in
    "") ;;
    --remove)
        rm -f "$lib/gray-gui" "$lib/gray" "$lib/release" "$lib/install.sh" "$entry" "$icon" "$data/applications/gray-gui-link.desktop"
        [ "$(readlink "$bin/gray-gui" 2>/dev/null)" != "$lib/gray-gui" ] || rm -f "$bin/gray-gui"
        rmdir "$lib" 2>/dev/null || true
        echo "Removed the Gray desktop app. $bin/gray and your chats in ~/.gray were kept."
        exit 0
        ;;
    *) echo "usage: install.sh [--remove]" >&2; exit 2 ;;
esac

missing=$(ldd "$here/gray-gui" 2>&1 | grep -E 'not found' || true)
if [ -n "$missing" ]; then
    echo "This system cannot run Gray:" >&2
    echo "$missing" >&2
    echo "On Ubuntu or Debian: sudo apt install libxcb1 libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libegl1 libvulkan1 mesa-vulkan-drivers" >&2
    exit 1
fi

place() {
    cp "$1" "$2.new"
    chmod "$3" "$2.new"
    mv -f "$2.new" "$2"
}

mkdir -p "$lib" "$bin" "$(dirname "$entry")" "$(dirname "$icon")"
place "$here/gray" "$bin/gray" 755
place "$here/gray-gui" "$lib/gray-gui" 755
place "$here/release" "$lib/release" 644
[ "$here" = "$lib" ] || place "$here/install.sh" "$lib/install.sh" 755
ln -sfn "$bin/gray" "$lib/gray"
ln -sfn "$lib/gray-gui" "$bin/gray-gui"
place "$here/gray-gui.png" "$icon" 644
sed "s|@APP@|$lib/gray-gui|" "$here/gray-gui.desktop" > "$entry"

echo "Installed Gray. Open it from your applications menu or run $bin/gray-gui."
echo "To remove it: $lib/install.sh --remove"
case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "Note: $bin is not on your PATH." ;;
esac
