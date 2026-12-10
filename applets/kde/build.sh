#!/usr/bin/env bash
# Build dist/ytm-rs.plasmoid: a zip of package/ with metadata.json at the root.
# Translations (po/*.po) are compiled with msgfmt into contents/locale/ of a
# staging copy, so the source tree stays free of generated files.
#
# EXPERIMENTAL: the resulting package has not been tested on a real Plasma.
set -euo pipefail
cd "$(dirname "$0")"

id="$(jq -r '.KPlugin.Id' package/metadata.json)"
[ "$id" = "io.github.jeansbitencourt.ytmrs" ] || { echo "unexpected plugin Id: $id" >&2; exit 1; }
domain="plasma_applet_${id}"

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
cp -a package/. "$stage/"

if command -v msgfmt >/dev/null 2>&1; then
    for po in po/*.po; do
        [ -e "$po" ] || continue
        lang="$(basename "$po" .po)"
        dest="$stage/contents/locale/$lang/LC_MESSAGES"
        mkdir -p "$dest"
        msgfmt --check -o "$dest/$domain.mo" "$po"
    done
else
    echo "warning: msgfmt not found, building WITHOUT translations (UI will be English only)" >&2
fi

mkdir -p dist
out="$PWD/dist/ytm-rs.plasmoid"
rm -f "$out"
if command -v zip >/dev/null 2>&1; then
    (cd "$stage" && zip -q -X -r "$out" metadata.json contents)
else
    python3 - "$stage" "$out" <<'PY'
import os, sys, zipfile
root, out = sys.argv[1:3]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for base, _, files in os.walk(root):
        for f in sorted(files):
            p = os.path.join(base, f)
            z.write(p, os.path.relpath(p, root))
PY
fi

echo "built $out"
echo "install:  kpackagetool6 --type Plasma/Applet --install \"$out\""
echo "upgrade:  kpackagetool6 --type Plasma/Applet --upgrade \"$out\""
