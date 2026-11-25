#!/usr/bin/env bash
# Build/check helper for the YTM-RS GNOME Shell extension.
#
#   ./build.sh check   syntax + unit tests (+ optional tools if installed)
#   ./build.sh pot     regenerate po/*.pot and merge it into po/*.po (needs xgettext/msgmerge)
#   ./build.sh pack    create dist/<uuid>.shell-extension.zip
#   ./build.sh clean   remove dist/
#
# Only node is needed for `check`; gnome-extensions, eslint, msgfmt, gjs,
# dbus-run-session and zip are used when present and skipped otherwise.
set -euo pipefail

cd "$(dirname "$0")"

UUID="ytm-rs@jeansbitencourt.github.io"
JS_SOURCES=(extension.js lib.js client.js cover.js)
EXTRA_SOURCES=(lib.js client.js cover.js)   # everything but extension.js, for `gnome-extensions pack`
DIST="dist"
ZIP="$DIST/$UUID.shell-extension.zip"

have() { command -v "$1" >/dev/null 2>&1; }
note() { printf '%s\n' "$*" >&2; }
die() { note "error: $*"; exit 1; }

cmd_check() {
    have node || die "node is required for 'check'"

    note "== metadata.json"
    node -e '
const m = JSON.parse(require("fs").readFileSync("metadata.json", "utf8"));
for (const k of ["uuid", "name", "description", "shell-version"])
  if (!m[k]) { console.error("missing key: " + k); process.exit(1); }
if (m.uuid !== process.argv[1]) { console.error("unexpected uuid"); process.exit(1); }
if (!Array.isArray(m["shell-version"]) || m["shell-version"].length === 0) process.exit(1);
console.log("ok, shell-version:", m["shell-version"].join(", "));
' "$UUID"

    note "== node --check (ESM syntax)"
    local f
    for f in "${JS_SOURCES[@]}"; do
        node --check --input-type=module < "$f" || die "syntax error in $f"
        note "ok  $f"
    done

    note "== node tests: lib.js unit tests + extension.js against stubbed shell modules"
    node --test tests/*.test.mjs

    if have msgfmt; then
        note "== msgfmt"
        local po
        for po in po/*.po; do
            msgfmt -c --check-format -o /dev/null "$po" || die "invalid $po"
            note "ok  $po"
        done
    else
        note "-- msgfmt not found: skipping .po validation"
    fi

    if have gjs && have dbus-run-session; then
        note "== gjs client smoke test (private session bus, fake daemon)"
        dbus-run-session -- gjs -m tests/gjs/client-smoke.js
    else
        note "-- gjs/dbus-run-session not found: skipping D-Bus client smoke test"
    fi

    if have eslint; then
        note "== eslint"
        eslint "${JS_SOURCES[@]}"
    else
        note "-- eslint not found: skipping lint"
    fi
}

cmd_pot() {
    have xgettext || die "xgettext is required for 'pot'"
    local pot="po/$UUID.pot"
    xgettext --from-code=UTF-8 --language=JavaScript -k_ -kgettext \
        --package-name=ytm-rs-gnome --msgid-bugs-address=https://github.com/jeansbitencourt/ytm-rs/issues \
        -o "$pot" extension.js
    if have msgmerge; then
        local po
        for po in po/*.po; do
            msgmerge --update --backup=none "$po" "$pot"
        done
    else
        note "-- msgmerge not found: .po files were not updated"
    fi
}

cmd_pack() {
    cmd_check
    mkdir -p "$DIST"
    if have gnome-extensions; then
        note "== gnome-extensions pack"
        local args=(pack --force --podir=po "--out-dir=$DIST")
        local f
        for f in "${EXTRA_SOURCES[@]}"; do args+=("--extra-source=$f"); done
        gnome-extensions "${args[@]}" .
    else
        have zip || die "neither gnome-extensions nor zip is installed"
        note "== gnome-extensions not found: building the zip by hand"
        local stage
        stage="$(mktemp -d)"
        # shellcheck disable=SC2064  # expand now: $stage is local to this function
        trap "rm -rf '$stage'" EXIT
        cp metadata.json stylesheet.css "${JS_SOURCES[@]}" "$stage/"
        if have msgfmt; then
            local po lang
            for po in po/*.po; do
                lang="$(basename "$po" .po)"
                mkdir -p "$stage/locale/$lang/LC_MESSAGES"
                msgfmt -o "$stage/locale/$lang/LC_MESSAGES/$UUID.mo" "$po"
            done
        else
            note "-- msgfmt not found: the zip will have no translations"
        fi
        rm -f "$ZIP"
        (cd "$stage" && zip -q -r "$OLDPWD/$ZIP" .)
    fi
    note "== $ZIP"
    have unzip && unzip -l "$ZIP" >&2 || true
}

cmd_clean() {
    rm -rf "$DIST"
}

case "${1:-check}" in
    check) cmd_check ;;
    pot) cmd_pot ;;
    pack) cmd_pack ;;
    clean) cmd_clean ;;
    *) die "usage: $0 {check|pot|pack|clean}" ;;
esac
