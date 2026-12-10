# shellcheck shell=bash
# shellcheck disable=SC2034  # globals are consumed by the scripts that source this file
# Shared helpers for bin/install and bin/uninstall. Sourced, never executed.

EX_OK=0
EX_FATAL=1
EX_PARTIAL=2
EX_USAGE=64

JSON=0
DRY_RUN=0
NONINTERACTIVE=0
ASSUME_YES=0

# Result collections (reported in the summary and in --json).
WARNINGS=()
PENDING=()

say() {
    if [ "$JSON" = 1 ]; then printf '%s\n' "$*" >&2; else printf '%s\n' "$*"; fi
}
note() { say "  $*"; }
warn() { WARNINGS+=("$*"); printf 'warning: %s\n' "$*" >&2; }
pending() { PENDING+=("$*"); }
die() {
    local code="$EX_FATAL"
    if [ "${1:-}" = "--usage" ]; then code="$EX_USAGE"; shift; fi
    printf 'error: %s\n' "$*" >&2
    exit "$code"
}

have() { command -v "$1" >/dev/null 2>&1; }

json_escape() {
    local s="$1"
    s=${s//\\/\\\\}
    s=${s//\"/\\\"}
    s=${s//$'\n'/\\n}
    s=${s//$'\r'/\\r}
    s=${s//$'\t'/\\t}
    printf '%s' "$s"
}

json_bool() { if [ "${1:-0}" = 1 ]; then printf 'true'; else printf 'false'; fi; }

json_array_of_strings() {
    local first=1 item
    printf '['
    for item in "$@"; do
        [ "$first" = 1 ] || printf ','
        first=0
        printf '"%s"' "$(json_escape "$item")"
    done
    printf ']'
}

sha256_of() {
    if have sha256sum; then sha256sum "$1" | cut -d' ' -f1
    elif have shasum; then shasum -a 256 "$1" | cut -d' ' -f1
    else die "sha256sum or shasum is required"; fi
}

# Paths are recorded in a JSON manifest parsed line by line: refuse anything that could break it.
assert_safe_path() {
    case "$1" in
        *'"'* | *'\'* | *'|'* | *$'\n'* | *$'\r'*)
            die "unsupported character in path: $1" ;;
    esac
}

resolve_dirs() {
    HOME_DIR="${HOME:?HOME is not set}"
    XDG_CONFIG="${XDG_CONFIG_HOME:-$HOME_DIR/.config}"
    XDG_DATA="${XDG_DATA_HOME:-$HOME_DIR/.local/share}"
    XDG_STATE="${XDG_STATE_HOME:-$HOME_DIR/.local/state}"
    PREFIX="${PREFIX:-$HOME_DIR/.local}"
    DESTDIR="${DESTDIR:-}"
    BINDIR="$PREFIX/bin"
    if [ "$PREFIX" = "$HOME_DIR/.local" ]; then DATADIR="$XDG_DATA"; else DATADIR="$PREFIX/share"; fi
    APPDIR="$DATADIR/applications"
    ICONDIR="$DATADIR/icons/hicolor/scalable/apps"
    STATEDIR="$XDG_STATE/ytm-rs"
    # Package builds must not write into the builder's home.
    if [ -n "$DESTDIR" ]; then STATEDIR="$(mktemp -d)"; fi
    MANIFEST="$STATEDIR/install-manifest.json"
    assert_safe_path "$BINDIR"; assert_safe_path "$DATADIR"; assert_safe_path "$XDG_CONFIG"; assert_safe_path "$STATEDIR"
}

# Prefix a path with DESTDIR (package builds).
dest() { printf '%s%s' "$DESTDIR" "$1"; }

run_or_say() {
    if [ "$DRY_RUN" = 1 ]; then note "[dry-run] $*"; return 0; fi
    "$@"
}

# Instance lock so two installers never interleave.
acquire_install_lock() {
    [ "$DRY_RUN" = 1 ] && return 0
    mkdir -p "$STATEDIR"
    LOCKFILE="$STATEDIR/install.lock"
    if have flock; then
        exec 9>"$LOCKFILE"
        flock -n 9 || die "another ytm-rs install/uninstall is running"
    else
        LOCKDIR="$LOCKFILE.d"
        mkdir "$LOCKDIR" 2>/dev/null || die "another ytm-rs install/uninstall is running ($LOCKDIR)"
        trap 'rmdir "$LOCKDIR" 2>/dev/null || true' EXIT
    fi
}
