#!/bin/sh
set -eu

repo=$(cd "$(dirname "$0")/.." && git rev-parse --path-format=absolute --git-common-dir)
host=${GRAY_BUILD_HOST:-}
bin=$HOME/.local/bin
state=${XDG_STATE_HOME:-$HOME/.local/state}/gray
mkdir -p "$bin" "$state"

usage() {
    echo "usage: install-local.sh [REF] | --watch BRANCH | --build DIR [gray|gray-gui]" >&2
    echo "       install-local.sh --watch-dev gray|gray-gui" >&2
    echo "--watch-dev quick-builds on save into target/gray-dev; restart the binary manually" >&2
    echo "--build puts this checkout, uncommitted files included, in DIR and installs nothing" >&2
    echo "--build uses the quick profile: fast to rebuild, not for release or benchmarks" >&2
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

build() {
    src='$HOME/.cache/gray-install'
    remote "[ -d $src/.git ] || git init -q $src" || return 1
    if [ -n "$host" ]; then
        url="$host:.cache/gray-install"
    else
        url="$HOME/.cache/gray-install"
    fi
    git --git-dir="$repo" push -q --no-verify --force "$url" "$1:refs/builds/$1" || return 1
    remote "set -e
        exec 9>$src.lock
        flock -n 9 || { echo 'waiting for another build to finish' >&2; flock 9; }
        [ \$(df --output=avail -m \$HOME | tail -1) -ge 6000 ] || { echo 'less than 6 GB free on the build machine' >&2; exit 1; }
        export PATH=\$HOME/.cargo/bin:\$HOME/zigvenv/bin:\$PATH
        cd $src
        git checkout -q -f --detach $1
        git update-ref refs/heads/built $1
        git update-ref -d refs/builds/$1
        export CARGO_TARGET_DIR=$src/target
        mkdir -p out
        rm -f out/*
        if [ '$3' != gray-gui ]; then
            nice -n 19 cargo zigbuild --profile $4 --locked --target x86_64-unknown-linux-musl -p gray >&2
            ln target/x86_64-unknown-linux-musl/$4/gray out/
        fi
        if [ '$3' != gray ]; then
            cd crates/gray-gui
            RUSTFLAGS='-L /usr/lib' nice -n 19 cargo zigbuild --profile $4 --locked --target x86_64-unknown-linux-gnu.2.39 >&2
            ln $src/target/x86_64-unknown-linux-gnu/$4/gray-gui $src/out/
        fi
        tar -C $src/out -I 'zstd -T0 -12' -cf - ." > "$2/build.tar" || { rm -f "$2/build.tar"; return 1; }
    tar -C "$2" -xf "$2/build.tar" && rm "$2/build.tar"
}

working_tree() (
    index=$(mktemp) || exit 1
    trap 'rm -f "$index"' EXIT
    cp "$(git rev-parse --git-path index)" "$index" || exit 1
    top=$(git rev-parse --show-toplevel) || exit 1
    export GIT_INDEX_FILE=$index
    git -C "$top" add -A && git -C "$top" write-tree
)

snapshot() {
    git commit-tree "$1" -p HEAD -m "build of uncommitted work"
}

watch_dev() {
    cd "$(dirname "$0")/.."
    dest=$PWD/target/gray-dev
    mkdir -p "$dest"
    stage=$(mktemp -d "$dest/.build.XXXXXXXX")
    trap 'rm -rf "$stage"' EXIT
    trap 'exit 130' INT TERM
    previous=
    tried=
    echo "Watching $PWD for changes to rebuild $1"
    while :; do
        if tree=$(working_tree); then
            if [ "$tree" = "$previous" ] && [ "$tree" != "$tried" ]; then
                tried=$tree
                echo "Building $1 (quick)"
                if sha=$(snapshot "$tree") && build "$sha" "$stage" "$1" quick &&
                    mv -f "$stage/$1" "$dest/$1"; then
                    echo "Ready: $dest/$1"
                else
                    echo "Build failed; waiting for changes" >&2
                fi
            fi
            previous=$tree
        else
            previous=
        fi
        sleep 1
    done
}

install_ref() {
    sha=$(git --git-dir="$repo" rev-parse --verify "$1^{commit}") || return 1
    new=$state/new
    mkdir -p "$new"
    build "$sha" "$new" "" release || return 1

    lib=$HOME/.local/lib/gray-gui
    mkdir -p "$lib"
    mv -f "$new/gray" "$bin/gray.new" || return 1
    mv -f "$new/gray-gui" "$lib/gray-gui.new" || return 1
    chmod 755 "$bin/gray.new" "$lib/gray-gui.new"
    said=$("$bin/gray.new" --version) || return 1
    hello=$(printf '' | timeout 60 "$bin/gray.new" --stdio --bare 2>/dev/null | head -1)
    case $hello in
        *'"protocol"'*) ;;
        *) echo "the new gray does not answer the desktop app, keeping the old one" >&2; return 1 ;;
    esac
    if ! timeout 5 "$lib/gray-gui.new" --version >/dev/null; then
        echo "The new Gray desktop app cannot start. Keeping the current installation." >&2
        return 1
    fi
    place "$state" "$bin/gray"
    place "$state" "$lib/gray-gui"
    ln -sfn "$bin/gray" "$lib/gray"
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
    --watch-dev)
        [ $# -eq 2 ] || usage
        case $2 in gray | gray-gui) watch_dev "$2" ;; *) usage ;; esac
        ;;
    --watch) [ $# -eq 2 ] || usage; watch "$2" ;;
    --build)
        [ $# -ge 2 ] || usage
        case ${3:-} in '' | gray | gray-gui) ;; *) usage ;; esac
        mkdir -p "$2"
        tree=$(working_tree)
        sha=$(snapshot "$tree")
        build "$sha" "$2" "${3:-}" quick
        ;;
    -*) usage ;;
    *) ref=$(git rev-parse --verify "${1:-HEAD}^{commit}"); install_ref "$ref" ;;
esac
