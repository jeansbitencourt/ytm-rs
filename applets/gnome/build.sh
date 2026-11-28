#!/usr/bin/env bash
# Build/check helper for the YTM-RS GNOME Shell extension.
#
#   ./build.sh check   syntax + unit tests (+ optional tools if installed)
#   ./build.sh pot     regenerate po/*.pot and merge it into po/*.po (needs xgettext/msgmerge)
#   ./build.sh pack    create dist/<uuid>.shell-extension.zip
#   ./build.sh clean   remove dist/
#
# `check` needs node; `pack` also requires msgfmt. Other integrations are optional.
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

require_msgfmt_for_pack() {
    have msgfmt && return

    local install_command=""
    if have apt; then
        install_command="sudo apt install gettext"
    elif have apt-get; then
        install_command="sudo apt-get install gettext"
    elif have dnf; then
        install_command="sudo dnf install gettext"
    elif have pacman; then
        install_command="sudo pacman -S --needed gettext"
    fi

    if [[ -n "$install_command" ]]; then
        die "msgfmt (gettext) is required for 'pack'. Install it with: $install_command"
    fi
    die "msgfmt (gettext) is required for 'pack'. Install the gettext package with your system package manager."
}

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
    local test_shell_version=""
    while (($#)); do
        case "$1" in
            --test-shell-version)
                (($# >= 2)) || die "--test-shell-version requires a major version"
                test_shell_version="$2"
                shift 2
                ;;
            *) die "unknown pack option: $1" ;;
        esac
    done

    if [[ -n "$test_shell_version" && ! "$test_shell_version" =~ ^[0-9]+$ ]]; then
        die "--test-shell-version must be a numeric GNOME Shell major version"
    fi

    require_msgfmt_for_pack
    cmd_check
    mkdir -p "$DIST"

    local root="$PWD"
    local output_dir="$root/$DIST"
    local stage
    stage="$(mktemp -d)"
    # Expand now because this trap runs after the function's local scope ends.
    # shellcheck disable=SC2064
    trap "rm -rf '$stage'" EXIT
    cp metadata.json stylesheet.css "${JS_SOURCES[@]}" "$stage/"

    if [[ -n "$test_shell_version" ]]; then
        note "== test package only: shell-version $test_shell_version (metadata.json remains unchanged)"
        node - "$stage/metadata.json" "$test_shell_version" <<'NODE'
const fs = require('fs');
const [path, version] = process.argv.slice(2);
const metadata = JSON.parse(fs.readFileSync(path, 'utf8'));
metadata['shell-version'] = [version];
metadata['version-name'] = `${metadata['version-name']}-test-${version}`;
fs.writeFileSync(path, `${JSON.stringify(metadata, null, 2)}\n`);
NODE
    fi

    rm -f "$ZIP"
    if have gnome-extensions; then
        note "== gnome-extensions pack"
        cp -a po "$stage/po"
        local args=(pack --force --podir=po "--out-dir=$output_dir")
        local f
        for f in "${EXTRA_SOURCES[@]}"; do args+=("--extra-source=$f"); done
        (cd "$stage" && gnome-extensions "${args[@]}" .)
    else
        have zip || die "neither gnome-extensions nor zip is installed"
        note "== gnome-extensions not found: building the zip by hand"
        local po lang
        for po in po/*.po; do
            lang="$(basename "$po" .po)"
            mkdir -p "$stage/locale/$lang/LC_MESSAGES"
            msgfmt -o "$stage/locale/$lang/LC_MESSAGES/$UUID.mo" "$po"
        done
        (cd "$stage" && zip -q -r "$root/$ZIP" .)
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
    pack) shift; cmd_pack "$@" ;;
    clean) cmd_clean ;;
    *) die "usage: $0 {check|pot|pack [--test-shell-version MAJOR]|clean}" ;;
esac
