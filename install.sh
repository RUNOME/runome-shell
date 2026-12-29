#!/bin/sh
# Installs or removes rnome-shell after it was built with "cargo build --release".
set -eu
cd "$(dirname "$0")"
built=${CARGO_TARGET_DIR:-target}/release
# Packages set DESTDIR to collect the files in a folder.
root=${DESTDIR:-}
files="\
755 $built/rnome-shell /usr/bin/rnome-shell
755 $built/rnome-unlock /usr/bin/rnome-unlock
644 data/rnome-unlock.pam /usr/lib/pam.d/rnome-unlock
644 data/rnome-shell.portal /usr/share/xdg-desktop-portal/portals/rnome-shell.portal"

case ${1:-install} in
install)
    echo "$files" | while read -r _ source _; do
        [ -f "$source" ] || { echo "$source is missing, run 'cargo build --release' first" >&2; exit 1; }
    done
    echo "$files" | while read -r mode source place; do
        install -Dm"$mode" "$source" "$root$place"
    done
    ;;
remove)
    echo "$files" | while read -r _ _ place; do
        rm -f "$root$place"
    done
    ;;
*)
    echo "usage: ./install.sh [install|remove]" >&2
    exit 2
    ;;
esac
