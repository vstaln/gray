#!/bin/sh
set -eu

repo=$(cd "$(dirname "$0")/.." && git rev-parse --path-format=absolute --git-common-dir)
host=${GRAY_BUILD_HOST:-}
bin=$HOME/.local/bin
state=${XDG_STATE_HOME:-$HOME/.local/state}/gray
mkdir -p "$bin" "$state"

usage() {
    echo "usage: install-local.sh [REF] | --watch BRANCH" >&2
    echo "GRAY_BUILD_HOST=HOST builds there over ssh instead of here" >&2
    exit 2
}

remote() {
    if [ -n "$host" ]; then
        ssh -o BatchMode=yes -o ServerAliveInterval=30 "$host" "$1"
    else
        nice -n 19 sh -c "$1"
    fi
}

place() {
    chmod 755 "$2.new"
    if [ -e "$2" ]; then
        ln -f "$2" "$1/$(basename "$2").previous"
    fi
    mv -f "$2.new" "$2"
}

install_ref() {
    sha=$(git --git-dir="$repo" rev-parse --verify "$1^{commit}") || return 1
    src='$HOME/.cache/gray-install'
    remote "set -e; [ -d $src/.git ] || git init -q $src; [ \$(df --output=avail -m \$HOME | tail -1) -ge 1500 ] || { echo 'less than 1.5 GB free on the build machine' >&2; exit 1; }" || return 1
    if [ -n "$host" ]; then
        url="$host:.cache/gray-install"
    else
        url="$HOME/.cache/gray-install"
    fi
    git --git-dir="$repo" push -q --no-verify --force "$url" "$sha:refs/heads/incoming" || return 1
    remote "set -e
        export PATH=\$HOME/.cargo/bin:\$HOME/zigvenv/bin:\$PATH
        cd $src
        git checkout -q -f --detach $sha
        export CARGO_TARGET_DIR=$src/target
        cargo zigbuild --release --locked --target x86_64-unknown-linux-musl -p gray
        cd crates/gray-gui
        RUSTFLAGS='-L /usr/lib' cargo zigbuild --release --locked --target x86_64-unknown-linux-gnu.2.39" || return 1

    lib=$HOME/.local/lib/gray-gui
    mkdir -p "$lib"
    remote "cat $src/target/x86_64-unknown-linux-musl/release/gray" > "$bin/gray.new" || return 1
    remote "cat $src/target/x86_64-unknown-linux-gnu/release/gray-gui" > "$lib/gray-gui.new" || return 1
    chmod 755 "$bin/gray.new" "$lib/gray-gui.new"
    said=$("$bin/gray.new" --version) || return 1
    hello=$(printf '' | timeout 60 "$bin/gray.new" --stdio --bare 2>/dev/null | head -1)
    case $hello in
        *'"protocol"'*) ;;
        *) echo "the new gray does not answer the desktop app, keeping the old one" >&2; return 1 ;;
    esac
    if ldd "$lib/gray-gui.new" | grep 'not found' >&2; then
        return 1
    fi
    place "$state" "$bin/gray"
    place "$state" "$lib/gray-gui"
    rm -f "$lib/gray"
    printf '#!/bin/sh\nGRAY_GUI_GRAY_BIN="${GRAY_GUI_GRAY_BIN:-$HOME/.local/bin/gray}" exec "$HOME/.local/lib/gray-gui/gray-gui" "$@"\n' > "$bin/gray-gui.new"
    chmod 755 "$bin/gray-gui.new"
    mv -f "$bin/gray-gui.new" "$bin/gray-gui"
    rm -f "$HOME/.cargo/bin/gray"
    echo "$sha" > "$state/installed"
    echo "installed $said from $(git --git-dir="$repo" log -1 --format='%h %s' "$sha")"
}

watch() {
    tried=$(cat "$state/installed" 2>/dev/null || true)
    while :; do
        now=$(git --git-dir="$repo" rev-parse --verify -q "refs/heads/$1" || true)
        if [ -n "$now" ] && [ "$now" != "$tried" ]; then
            sleep 20
            [ "$now" = "$(git --git-dir="$repo" rev-parse "refs/heads/$1")" ] || continue
            if [ -n "$host" ] && ! ssh -o BatchMode=yes -o ConnectTimeout=10 "$host" true 2>/dev/null; then
                sleep 60
                continue
            fi
            tried=$now
            date '+%F %T'
            if (install_ref "$now") > "$state/install.log" 2>&1; then
                tail -1 "$state/install.log"
            else
                tail -30 "$state/install.log"
                notify-send -a Gray "Gray was not reinstalled" "The build of $(git --git-dir="$repo" log -1 --format='%h %s' "$now") failed. See $state/install.log" 2>/dev/null || true
            fi
        fi
        sleep 15
    done
}

case ${1:-HEAD} in
    --watch) [ $# -eq 2 ] || usage; watch "$2" ;;
    -*) usage ;;
    *) ref=$(git rev-parse --verify "${1:-HEAD}^{commit}"); install_ref "$ref" ;;
esac
