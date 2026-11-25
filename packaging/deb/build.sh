#!/usr/bin/env bash
# Builds .deb packages from a staged tree produced by bin/install (DESTDIR). UNTESTED here: needs dpkg-deb.
# Usage: packaging/deb/build.sh [outdir]   (run bin/build first, or set YTM_BUILT_BINARY)
set -euo pipefail
ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
# shellcheck source=packaging/common/metadata.env
. "$ROOT/packaging/common/metadata.env"
OUT="${1:-$ROOT/build/deb}"
VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$ROOT/Cargo.toml" | head -n1)"
command -v dpkg-deb >/dev/null || { echo "dpkg-deb not found" >&2; exit 1; }
case "$(uname -m)" in x86_64) DEBARCH=amd64 ;; aarch64) DEBARCH=arm64 ;; *) echo "unsupported arch" >&2; exit 1 ;; esac
mkdir -p "$OUT"

build_pkg() { # name desktop depends description [extra install args]
    local name="$1" desktop="$2" depends="$3" desc="$4"; shift 4
    local stage; stage="$(mktemp -d)"
    DESTDIR="$stage" YTM_BUILT_BINARY="${YTM_BUILT_BINARY:-$ROOT/build/ytm-rs}" \
        "$ROOT/bin/install" --skip-build --non-interactive --prefix /usr --desktop "$desktop" "$@" >/dev/null
    if [ "$name" = "$PKG_NAME" ]; then
        install -Dm644 "$ROOT/LICENSE" "$stage/usr/share/doc/$name/copyright"
    fi
    mkdir -p "$stage/DEBIAN"
    cat >"$stage/DEBIAN/control" <<CTRL
Package: $name
Version: $VERSION
Section: sound
Priority: optional
Architecture: $DEBARCH
Maintainer: $PKG_MAINTAINER
Depends: $depends
Homepage: $PKG_URL
Description: $desc
 $PKG_DESCRIPTION
CTRL
    dpkg-deb --root-owner-group --build "$stage" "$OUT/${name}_${VERSION}_${DEBARCH}.deb"
    rm -rf "$stage"
}

build_pkg ytm-rs none "mpv, yt-dlp, libc6, libasound2t64 | libasound2, dbus" "$PKG_SUMMARY"
build_pkg ytm-rs-waybar waybar "ytm-rs (= $VERSION)" "YTM-RS module for Waybar" --no-core
build_pkg ytm-rs-gnome gnome "ytm-rs (= $VERSION), gnome-shell" "YTM-RS GNOME Shell extension (experimental)" --no-core
build_pkg ytm-rs-kde kde "ytm-rs (= $VERSION), plasma-workspace" "YTM-RS KDE Plasma widget (experimental)" --no-core
build_pkg ytm-rs-omarchy omarchy "ytm-rs (= $VERSION)" "YTM-RS Omarchy bar widget files" --no-core
echo "Packages in $OUT (the COSMIC applet needs libcosmic: build it with applets/cosmic and package separately)"
