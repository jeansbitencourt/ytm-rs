#!/usr/bin/env bash
# Regenerate po/*.pot from the QML sources and merge it into every po/*.po.
# Requires gettext (xgettext, msgmerge).
set -euo pipefail
cd "$(dirname "$0")/.."

domain="plasma_applet_io.github.jeansbitencourt.ytmrs"
pot="po/${domain}.pot"

# xgettext has no QML parser; JavaScript mode understands the i18n("...") calls.
find package/contents -name '*.qml' | sort | xargs xgettext \
    --language=JavaScript --from-code=UTF-8 --no-wrap --add-comments=i18n \
    -kde -ki18n:1 -ki18nc:1c,2 -ki18np:1,2 -ki18ncp:1c,2,3 \
    --package-name="ytm-rs-kde" --msgid-bugs-address="https://github.com/jeansbitencourt/ytm-rs/issues" \
    -o "$pot"

for po in po/*.po; do
    [ -e "$po" ] || continue
    msgmerge --quiet --no-wrap --update --backup=none "$po" "$pot"
done
echo "updated $pot"
