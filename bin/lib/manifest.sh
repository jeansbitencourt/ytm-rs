# shellcheck shell=bash
# shellcheck disable=SC2034  # globals are consumed by the scripts that source this file
# Install manifest ($XDG_STATE_HOME/ytm-rs/install-manifest.json), the rollback journal and
# atomic file commits. The manifest is written one entry per line so uninstall can read it back
# without a JSON tool. It never contains secrets.

MF_FILES=()   # "integration|sha256|path"
MF_DIRS=()    # "integration|path"
MF_INTS=()    # "name|installed|registered|enabled|added_to_panel|needs_relogin|manual_action|experimental"
MF_VERSION=""
MF_PREFIX=""
JOURNAL=()    # "restore|target|backup" or "remove|target"
BACKUP_DIR=""

manifest_load() {
    MF_FILES=(); MF_DIRS=(); MF_INTS=()
    [ -f "$MANIFEST" ] || return 0
    local line
    while IFS= read -r line; do
        case "$line" in
            *'"kind": "file"'*)
                MF_FILES+=("$(printf '%s' "$line" | sed -n 's/.*"integration": "\([^"]*\)".*"sha256": "\([^"]*\)".*"path": "\([^"]*\)".*/\1|\2|\3/p')") ;;
            *'"kind": "dir"'*)
                MF_DIRS+=("$(printf '%s' "$line" | sed -n 's/.*"integration": "\([^"]*\)".*"path": "\([^"]*\)".*/\1|\2/p')") ;;
            *'"kind": "integration"'*)
                MF_INTS+=("$(printf '%s' "$line" | sed -n 's/.*"name": "\([^"]*\)".*"installed": \([a-z]*\).*"registered": \([a-z]*\).*"enabled": \([a-z]*\).*"added_to_panel": \([a-z]*\).*"needs_relogin": \([a-z]*\).*"manual_action_required": \([a-z]*\).*"experimental": \([a-z]*\).*/\1|\2|\3|\4|\5|\6|\7|\8/p' | sed 's/true/1/g; s/false/0/g')") ;;
        esac
    done <"$MANIFEST"
    MF_VERSION="$(sed -n 's/.*"version": "\([^"]*\)".*/\1/p' "$MANIFEST" | head -n1)"
}

mf_record_file() { # integration path
    local integration="$1" path="$2" sha entry
    assert_safe_path "$path"
    sha="$(sha256_of "$(dest "$path")")"
    local new="$integration|$sha|$path" kept=() e
    for e in "${MF_FILES[@]+"${MF_FILES[@]}"}"; do
        [ "${e##*|}" = "$path" ] || kept+=("$e")
    done
    MF_FILES=("${kept[@]+"${kept[@]}"}" "$new")
}

mf_record_dir() { # integration path
    assert_safe_path "$2"
    local e
    for e in "${MF_DIRS[@]+"${MF_DIRS[@]}"}"; do [ "$e" = "$1|$2" ] && return 0; done
    MF_DIRS+=("$1|$2")
}

mf_set_integration() { # name installed registered enabled panel relogin manual experimental
    local name="$1" kept=() e
    for e in "${MF_INTS[@]+"${MF_INTS[@]}"}"; do
        [ "${e%%|*}" = "$name" ] || kept+=("$e")
    done
    local joined
    joined="$(IFS='|'; printf '%s' "$*")"
    MF_INTS=("${kept[@]+"${kept[@]}"}" "$joined")
}

manifest_write() { # version
    mkdir -p "$STATEDIR"
    local tmp="$MANIFEST.tmp.$$" e first
    {
        printf '{\n  "schema": 1,\n  "version": "%s",\n  "installed_at": "%s",\n  "prefix": "%s",\n' \
            "$(json_escape "$1")" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$(json_escape "$PREFIX")"
        printf '  "entries": [\n'
        first=1
        for e in "${MF_FILES[@]+"${MF_FILES[@]}"}"; do
            IFS='|' read -r i s p <<<"$e"
            [ "$first" = 1 ] || printf ',\n'; first=0
            printf '    {"kind": "file", "integration": "%s", "sha256": "%s", "path": "%s"}' "$i" "$s" "$p"
        done
        for e in "${MF_DIRS[@]+"${MF_DIRS[@]}"}"; do
            IFS='|' read -r i p <<<"$e"
            [ "$first" = 1 ] || printf ',\n'; first=0
            printf '    {"kind": "dir", "integration": "%s", "path": "%s"}' "$i" "$p"
        done
        for e in "${MF_INTS[@]+"${MF_INTS[@]}"}"; do
            IFS='|' read -r n a b c d f g h <<<"$e"
            [ "$first" = 1 ] || printf ',\n'; first=0
            printf '    {"kind": "integration", "name": "%s", "installed": %s, "registered": %s, "enabled": %s, "added_to_panel": %s, "needs_relogin": %s, "manual_action_required": %s, "experimental": %s}' \
                "$n" "$(json_bool "$a")" "$(json_bool "$b")" "$(json_bool "$c")" "$(json_bool "$d")" "$(json_bool "$f")" "$(json_bool "$g")" "$(json_bool "$h")"
        done
        printf '\n  ]\n}\n'
    } >"$tmp"
    mv -f "$tmp" "$MANIFEST"
}

# --- atomic commits with rollback -----------------------------------------------------------

journal_init() {
    BACKUP_DIR="$STATEDIR/backups/$(date -u +%Y%m%dT%H%M%SZ)-$$"
    JOURNAL=()
}

# commit_file SRC DST MODE: copy through a temp file in the destination directory, then rename.
# An existing, different file is backed up first and restored on rollback.
commit_file() {
    local src="$1" dst target tmp mode="$3"
    dst="$2"; target="$(dest "$dst")"
    assert_safe_path "$dst"
    mkdir -p "$(dirname "$target")"
    if [ -e "$target" ] && cmp -s "$src" "$target"; then
        chmod "$mode" "$target" 2>/dev/null || true
        return 0
    fi
    if [ -e "$target" ]; then
        mkdir -p "$BACKUP_DIR"
        local backup
        backup="$BACKUP_DIR/$(printf '%s' "$dst" | tr '/' '_')"
        cp -p "$target" "$backup"
        JOURNAL+=("restore|$target|$backup")
    else
        JOURNAL+=("remove|$target")
    fi
    tmp="$(dirname "$target")/.$(basename "$target").new.$$"
    install -m "$mode" "$src" "$tmp"
    mv -f "$tmp" "$target"
}

rollback() {
    local i entry kind a b
    for ((i=${#JOURNAL[@]}-1; i>=0; i--)); do
        IFS='|' read -r kind a b <<<"${JOURNAL[i]}"
        case "$kind" in
            restore) cp -p "$b" "$a" 2>/dev/null || true ;;
            remove) rm -f "$a" 2>/dev/null || true ;;
        esac
    done
    JOURNAL=()
}
