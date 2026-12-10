#!/usr/bin/env bash
# Installer tests. Everything runs in throw-away HOME/XDG dirs with fake desktop tools in PATH; the
# real home, panels and processes are never touched. Run: tests/installer/run.sh
set -uo pipefail

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
PASS=0; FAIL=0

ok() { PASS=$((PASS + 1)); printf '  ok   %s\n' "$1"; }
bad() { FAIL=$((FAIL + 1)); printf '  FAIL %s\n' "$1"; }
check() { # description command...
    local d="$1"; shift
    if "$@" >/dev/null 2>&1; then ok "$d"; else bad "$d"; fi
}

# A fake core binary and fake tools that log their calls.
FAKEBIN="$WORK/fakebin"; mkdir -p "$FAKEBIN"
cat >"$WORK/ytm-rs" <<'EOS'
#!/bin/sh
[ "$1" = "--version" ] && { echo "ytm-rs 0.0.0-test"; exit 0; }
exit 0
EOS
chmod +x "$WORK/ytm-rs"
for t in omarchy-shell gnome-extensions kpackagetool6 mpv yt-dlp; do
    cat >"$FAKEBIN/$t" <<EOS
#!/bin/sh
echo "$t \$*" >>"\${CALLS_LOG:-/dev/null}"
case "$t \$1" in "gnome-extensions info") exit "\${FAKE_GNOME_INFO_RC:-0}" ;; esac
exit 0
EOS
    chmod +x "$FAKEBIN/$t"
done
printf '%s\n' '#!/bin/sh' 'echo "unexpected sudo $*" >>"${CALLS_LOG:-/dev/null}"' 'exit 99' >"$FAKEBIN/sudo"
chmod +x "$FAKEBIN/sudo"

# fresh_env NAME -> sets H (home) and env prefix in ENVV
fresh_env() {
    H="$WORK/$1"; rm -rf "$H"; mkdir -p "$H/home" "$H/run"
    CALLS="$H/calls.log"; : >"$CALLS"
    ENVV=(env -i "PATH=$FAKEBIN:/usr/bin:/bin" "HOME=$H/home" "XDG_RUNTIME_DIR=$H/run" "CALLS_LOG=$CALLS"
          "YTM_BUILT_BINARY=$WORK/ytm-rs" "YTM_INSTALL_FAKE_PROCS=${FAKE_PROCS:-}")
}
install() { "${ENVV[@]}" "$ROOT/bin/install" --skip-build --non-interactive "$@"; }
tree_hash() { (cd "$1" && find . -type f -print0 | sort -z | xargs -0 sha256sum 2>/dev/null | sha256sum); }

echo "== detection fixtures (shared with cargo test)"
n=0
while IFS=$'\t' read -r name envs procs want_desktop want_integration; do
    case "$name" in '' | '#'*) continue ;; esac
    fresh_env "det-$name"
    pairs=(); [ "$envs" = "-" ] || read -ra pairs <<<"$envs"
    [ "$procs" = "-" ] && procs=""
    out="$(env -i "PATH=/usr/bin:/bin" "HOME=$H/home" "YTM_INSTALL_FAKE_PROCS=$procs" "${pairs[@]+"${pairs[@]}"}" \
        "$ROOT/bin/install" --doctor --json 2>/dev/null)"
    got_desktop="$(printf '%s' "$out" | sed -n 's/.*"desktop": "\([^"]*\)".*/\1/p')"
    got_int="$(printf '%s' "$out" | sed -n 's/.*"detected_integration": "\([^"]*\)".*/\1/p')"
    if [ "$got_desktop" = "$want_desktop" ] && [ "$got_int" = "$want_integration" ]; then n=$((n + 1)); else
        bad "fixture $name: got $got_desktop/$got_int, want $want_desktop/$want_integration"; fi
done <"$ROOT/tests/fixtures/detection.tsv"
[ "$n" -ge 20 ] && ok "$n detection fixtures match" || bad "only $n fixtures matched"

echo "== Omarchy widget contract (real behaviour, kept stable by the migration)"
QML="$ROOT/applets/omarchy/jeansbitencourt.ytm-rs/BarWidget.qml"
check "left click focuses/opens the TUI" bash -c "grep -A3 'Qt.LeftButton' '$QML' | grep -q 'ctl focus'"
check "middle click toggles like" bash -c "grep -A3 'Qt.MiddleButton' '$QML' | grep -q 'ctl like'"
check "right click opens the popup" bash -c "grep -A3 'Qt.RightButton' '$QML' | grep -qi 'popup'"
check "wheel handler present" grep -q 'onWheelMoved' "$QML"
check "FileView watches the legacy status.json" grep -q 'status.json' "$QML"
check "plugin id and entry point unchanged" bash -c "grep -q '\"id\": \"jeansbitencourt.ytm-rs\"' '$ROOT/applets/omarchy/jeansbitencourt.ytm-rs/manifest.json' && grep -q 'BarWidget.qml' '$ROOT/applets/omarchy/jeansbitencourt.ytm-rs/manifest.json'"

echo "== argument handling"
fresh_env args
"${ENVV[@]}" "$ROOT/bin/install" --desktop bogus >/dev/null 2>&1; [ $? -eq 64 ] && ok "invalid --desktop exits 64" || bad "invalid --desktop exit code"
"${ENVV[@]}" "$ROOT/bin/install" --nonsense >/dev/null 2>&1; [ $? -eq 64 ] && ok "unknown option exits 64" || bad "unknown option exit code"
"${ENVV[@]}" "$ROOT/bin/install" --desktop none --activate >/dev/null 2>&1; [ $? -eq 64 ] && ok "--activate with none exits 64" || bad "--activate with none"

echo "== dry-run writes nothing"
fresh_env dry
rm -f "$H/calls.log"
before="$(tree_hash "$H")"
install --dry-run --desktop waybar >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && ok "dry-run exits 0" || bad "dry-run exit $rc"
grep -q "dry run: nothing was written" "$H/out.txt" && ok "dry-run says so" || bad "dry-run message"
[ ! -e "$H/home/.local/bin/ytm-rs" ] && [ ! -e "$H/home/.local/state/ytm-rs" ] && ok "dry-run created no files" || bad "dry-run created files"
rm -f "$H/out.txt" "$H/calls.log"; after="$(tree_hash "$H")"; [ "$before" = "$after" ] && ok "tree unchanged" || bad "tree changed"

echo "== none: core only, no panel files"
fresh_env none
install --desktop none >/dev/null 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0" || bad "exit $rc"
check "binary installed" test -x "$H/home/.local/bin/ytm-rs"
check "desktop entry uses absolute Exec" grep -q "^Exec=$H/home/.local/bin/ytm-rs launch" "$H/home/.local/share/applications/ytm-rs.desktop"
check "desktop actions also use absolute Exec" bash -c "! grep -q '^Exec=ytm-rs ' '$H/home/.local/share/applications/ytm-rs.desktop'"
check "desktop entry lets launch choose its terminal" grep -q '^Terminal=false$' "$H/home/.local/share/applications/ytm-rs.desktop"
check "manifest written" test -f "$H/home/.local/state/ytm-rs/install-manifest.json"
[ ! -d "$H/home/.config" ] && ok "no config/panel dirs created" || bad "config dir created: $(ls -A "$H/home/.config")"

echo "== waybar: existing user config is never touched"
fresh_env waybar
mkdir -p "$H/home/.config/waybar"
printf '// my config\n{ "layer": "top" }\n' >"$H/home/.config/waybar/config.jsonc"
printf 'window { color: red; }\n' >"$H/home/.config/waybar/style.css"
cfg_before="$(tree_hash "$H/home/.config/waybar")"
install --desktop waybar >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0 (manual steps are not failures)" || bad "exit $rc"
[ "$cfg_before" = "$(tree_hash "$H/home/.config/waybar")" ] && ok "waybar config and css untouched" || bad "waybar files changed"
check "module snippet installed" test -f "$H/home/.config/ytm-rs/waybar/ytm-rs.module.jsonc"
grep -q "pending: Waybar: merge" "$H/out.txt" && ok "manual action explained" || bad "no manual instruction"

echo "== idempotent reinstall"
m1="$(cat "$H/home/.local/state/ytm-rs/install-manifest.json" | sed '/installed_at/d')"
install --desktop waybar >/dev/null 2>&1; rc=$?
m2="$(cat "$H/home/.local/state/ytm-rs/install-manifest.json" | sed '/installed_at/d')"
[ $rc -eq 0 ] && [ "$m1" = "$m2" ] && ok "manifest identical, no duplicates" || bad "reinstall changed the manifest"
[ "$(grep -c '"kind": "file"' "$H/home/.local/state/ytm-rs/install-manifest.json")" -eq "$(printf '%s\n' "$m2" | grep -c '"kind": "file"')" ] && ok "stable entry count" || bad "entry count"

echo "== omarchy: same plugin id, rescan only in an active Omarchy session"
FAKE_PROCS="quickshell" fresh_env omarchy
env "${ENVV[@]}" XDG_CURRENT_DESKTOP=Hyprland DESKTOP_SESSION=omarchy WAYLAND_DISPLAY=w-1 HYPRLAND_INSTANCE_SIGNATURE=x \
    "$ROOT/bin/install" --skip-build --non-interactive >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0" || bad "exit $rc ($(tail -3 "$H/out.txt"))"
check "plugin dir uses the original id" test -f "$H/home/.config/omarchy/plugins/jeansbitencourt.ytm-rs/BarWidget.qml"
grep -q "omarchy-shell shell rescanPlugins" "$CALLS" && ok "rescan called in the Omarchy session" || bad "no rescan"
grep -q '"enabled": true' "$H/home/.local/state/ytm-rs/install-manifest.json" && ok "state: enabled" || bad "state not recorded"
# Upgrade preserves foreign files in the plugin dir.
echo "user" >"$H/home/.config/omarchy/plugins/jeansbitencourt.ytm-rs/user-settings.json"
env "${ENVV[@]}" XDG_CURRENT_DESKTOP=Hyprland DESKTOP_SESSION=omarchy WAYLAND_DISPLAY=w-1 HYPRLAND_INSTANCE_SIGNATURE=x \
    "$ROOT/bin/install" --skip-build --non-interactive >/dev/null 2>&1
check "foreign file in plugin dir preserved on upgrade" test -f "$H/home/.config/omarchy/plugins/jeansbitencourt.ytm-rs/user-settings.json"

echo "== override without a matching session does not activate"
fresh_env override
install --desktop omarchy --activate >/dev/null 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0" || bad "exit $rc"
grep -q rescanPlugins "$CALLS" && bad "rescan ran outside an Omarchy session" || ok "no activation outside the session"

echo "== gnome: experimental, not enabled by default"
fresh_env gnome
install --desktop gnome >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0" || bad "exit $rc"
check "files copied to the per-user extension dir" test -f "$H/home/.local/share/gnome-shell/extensions/ytm-rs@jeansbitencourt.github.io/extension.js"
grep -q "gnome-extensions enable" "$CALLS" && bad "enabled without --activate" || ok "not enabled without --activate"
grep -q "EXPERIMENTAL" "$H/out.txt" && ok "labelled experimental" || bad "no experimental notice"
echo "-- gnome with --activate in an active GNOME session; extension unknown to the Shell"
fresh_env gnome2
FAKE_GNOME_INFO_RC=1 env "${ENVV[@]}" FAKE_GNOME_INFO_RC=1 XDG_CURRENT_DESKTOP=GNOME WAYLAND_DISPLAY=w-0 \
    "$ROOT/bin/install" --skip-build --non-interactive --desktop gnome --activate >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && grep -q "log out and back in" "$H/out.txt" && ok "asks for re-login instead of failing" || bad "re-login guidance missing (rc=$rc)"
grep -q '"needs_relogin": true' "$H/home/.local/state/ytm-rs/install-manifest.json" && ok "needs_relogin recorded" || bad "needs_relogin not recorded"

echo "== kde"
fresh_env kde
install --desktop kde >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0" || bad "exit $rc"
check "plasmoid installed (kpackagetool6 or per-user dir)" bash -c "grep -q kpackagetool6 '$CALLS' || test -f '$H/home/.local/share/plasma/plasmoids/io.github.jeansbitencourt.ytmrs/metadata.json'"
grep -q "Add Widgets" "$H/out.txt" && ok "panel addition left manual" || bad "no manual panel instruction"

echo "== cosmic: preflight diagnoses xkbcommon without installing packages"
COSMIC_EMPTY_PC="$WORK/cosmic-empty-pc"; mkdir -p "$COSMIC_EMPTY_PC"
COSMIC_TEST_PC="$WORK/cosmic-test-pc"; mkdir -p "$COSMIC_TEST_PC"
printf '%s\n' 'prefix=/usr' 'exec_prefix=${prefix}' 'libdir=${prefix}/lib' 'includedir=${prefix}/include' \
    'Name: xkbcommon' 'Description: installer test fixture' 'Version: 1.0' \
    'Libs: -L${libdir} -lxkbcommon' 'Cflags: -I${includedir}' >"$COSMIC_TEST_PC/xkbcommon.pc"
fresh_env cosmicdoctor
# The package hint depends on the host package manager: pin it with a fake pacman so the test
# gives the same result on Arch, Ubuntu (CI), Fedora, etc.
FAKE_PM="$WORK/fake-pm"; mkdir -p "$FAKE_PM"
printf '%s\n' '#!/bin/sh' 'exit 0' >"$FAKE_PM/pacman"; chmod +x "$FAKE_PM/pacman"
env "${ENVV[@]}" "PATH=$FAKEBIN:$FAKE_PM:/usr/bin:/bin" PKG_CONFIG_LIBDIR="$COSMIC_EMPTY_PC" "$ROOT/bin/install" --doctor --json --desktop cosmic >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && grep -q '"missing_integration": \["xkbcommon (pkg-config module)"\]' "$H/out.txt" && ok "doctor reports missing xkbcommon" || bad "doctor did not report missing xkbcommon (rc=$rc)"
grep -q 'sudo pacman -S --needed libxkbcommon' "$H/out.txt" && ok "doctor prints the Arch package hint" || bad "doctor package hint missing"
grep -q 'unexpected sudo' "$CALLS" && bad "doctor ran sudo" || ok "doctor did not run sudo"
fresh_env cosmicdoctorpresent
env "${ENVV[@]}" CARGO_TARGET_DIR="$WORK/cosmic-doctor-target" PKG_CONFIG_LIBDIR="$COSMIC_TEST_PC" \
    "$ROOT/bin/install" --doctor --desktop cosmic >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && grep -q 'COSMIC build dependencies: ok' "$H/out.txt" && ok "doctor accepts a present xkbcommon.pc" || bad "doctor rejected a present xkbcommon.pc (rc=$rc)"

echo "== cosmic: missing xkbcommon skips applet build, keeps core and exits 2"
COSMIC_BUILD_BIN="$WORK/cosmic-build-bin"; mkdir -p "$COSMIC_BUILD_BIN"
printf '%s\n' '#!/bin/sh' 'echo "cargo $*" >>"$CARGO_CALLS_LOG"' \
    'mkdir -p "$CARGO_TARGET_DIR/release"' \
    'cp "$FAKE_COSMIC_BIN" "$CARGO_TARGET_DIR/release/ytm-rs-cosmic"' \
    'chmod +x "$CARGO_TARGET_DIR/release/ytm-rs-cosmic"' >"$COSMIC_BUILD_BIN/cargo"
chmod +x "$COSMIC_BUILD_BIN/cargo"
fresh_env cosmicmissing
rm -f "$WORK/cargo-called"
env "${ENVV[@]}" PATH="$COSMIC_BUILD_BIN:$FAKEBIN:/usr/bin:/bin" CARGO_TARGET_DIR="$WORK/cosmic-missing-target" \
    PKG_CONFIG_LIBDIR="$COSMIC_EMPTY_PC" CARGO_CALLS_LOG="$WORK/cargo-called" FAKE_COSMIC_BIN="$WORK/ytm-rs" \
    "$ROOT/bin/install" --skip-build --non-interactive --desktop cosmic >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 2 ] && ok "missing library exits 2" || bad "missing library exit $rc"
check "core installed anyway" test -x "$H/home/.local/bin/ytm-rs"
grep -q 'core=yes integration=cosmic installed=false' "$H/out.txt" && ok "summary reports core=yes" || bad "install summary did not report core=yes"
grep -q 'missing COSMIC build dependencies: xkbcommon' "$H/out.txt" && ok "failure names xkbcommon" || bad "failure did not name xkbcommon"
[ ! -e "$WORK/cargo-called" ] && ok "missing library prevented cargo from running" || bad "cargo ran despite missing library"
grep -q 'unexpected sudo' "$CALLS" && bad "installer ran sudo" || ok "installer did not run sudo"

echo "-- cosmic with a present xkbcommon.pc builds and installs the applet"
fresh_env cosmicpresent
rm -rf "$WORK/cosmic-present-target"; rm -f "$WORK/cargo-called"
env "${ENVV[@]}" PATH="$COSMIC_BUILD_BIN:$FAKEBIN:/usr/bin:/bin" CARGO_TARGET_DIR="$WORK/cosmic-present-target" \
    PKG_CONFIG_LIBDIR="$COSMIC_TEST_PC" CARGO_CALLS_LOG="$WORK/cargo-called" FAKE_COSMIC_BIN="$WORK/ytm-rs" \
    "$ROOT/bin/install" --skip-build --non-interactive --desktop cosmic >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 0 ] && ok "present library allows installation" || bad "present library install exit $rc ($(tail -3 "$H/out.txt"))"
check "cargo built the applet" grep -q '^cargo build --release --locked$' "$WORK/cargo-called"
check "built applet installed" test -x "$H/home/.local/bin/ytm-rs-cosmic"

echo "-- cosmic applet build failure still leaves a usable core"
mkdir -p "$WORK/fail-cargo-bin"
printf '%s\n' '#!/bin/sh' 'echo "cargo $*" >>"$CARGO_CALLS_LOG"' 'echo "fake cargo: failing on purpose" >&2' 'exit 101' >"$WORK/fail-cargo-bin/cargo"
chmod +x "$WORK/fail-cargo-bin/cargo"
fresh_env cosmicbuildfailure
rm -f "$WORK/cargo-called"
env "${ENVV[@]}" PATH="$WORK/fail-cargo-bin:$FAKEBIN:/usr/bin:/bin" CARGO_TARGET_DIR="$WORK/cosmic-fail-target" \
    PKG_CONFIG_LIBDIR="$COSMIC_TEST_PC" CARGO_CALLS_LOG="$WORK/cargo-called" \
    "$ROOT/bin/install" --skip-build --non-interactive --desktop cosmic >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 2 ] && ok "failed applet build exits 2" || bad "failed applet build exit $rc"
check "core remains usable after applet build failure" test -x "$H/home/.local/bin/ytm-rs"

echo "-- cosmic with a prebuilt applet does not need build libraries"
fresh_env cosmic2
cp "$WORK/ytm-rs" "$WORK/cosmic-bin"
env "${ENVV[@]}" PKG_CONFIG_LIBDIR="$COSMIC_EMPTY_PC" YTM_COSMIC_BIN="$WORK/cosmic-bin" \
    "$ROOT/bin/install" --skip-build --non-interactive --desktop cosmic >/dev/null 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0" || bad "exit $rc"
check "applet binary + desktop entry installed" bash -c "test -x '$H/home/.local/bin/ytm-rs-cosmic' && grep -q 'X-CosmicApplet=true' '$H/home/.local/share/applications/io.github.jeansbitencourt.YtmRsApplet.desktop'"

echo "== DESTDIR: packaging, no manifest, no activation"
fresh_env destdir
DESTDIR="$H/pkg" env "${ENVV[@]}" DESTDIR="$H/pkg" "$ROOT/bin/install" --skip-build --non-interactive --prefix /usr --desktop waybar >/dev/null 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0" || bad "exit $rc"
check "files under DESTDIR" test -x "$H/pkg/usr/bin/ytm-rs"
check "desktop entry keeps the plain 'ytm-rs' Exec" grep -q '^Exec=ytm-rs launch' "$H/pkg/usr/share/applications/ytm-rs.desktop"
[ ! -e "$H/home/.local/state/ytm-rs/install-manifest.json" ] && ok "no manifest for package builds" || bad "manifest written"

echo "== --no-core + system layout (integration packages)"
fresh_env nocore
env "${ENVV[@]}" DESTDIR="$H/pkg" "$ROOT/bin/install" --skip-build --non-interactive --no-core --prefix /usr --desktop gnome >/dev/null 2>&1; rc=$?
[ $rc -eq 0 ] && ok "exit 0" || bad "exit $rc"
check "gnome extension under /usr/share/gnome-shell/extensions" test -f "$H/pkg/usr/share/gnome-shell/extensions/ytm-rs@jeansbitencourt.github.io/extension.js"
[ ! -e "$H/pkg/usr/bin/ytm-rs" ] && ok "core binary not in the integration package" || bad "core leaked into the integration package"
[ ! -e "$H/home/.local/state/ytm-rs" ] && ok "builder home untouched" || bad "state written to the builder home"
for d in kde:usr/share/plasma/plasmoids/io.github.jeansbitencourt.ytmrs/metadata.json waybar:usr/share/ytm-rs/waybar/ytm-rs.module.jsonc omarchy:usr/share/ytm-rs/omarchy/jeansbitencourt.ytm-rs/manifest.json; do
    env "${ENVV[@]}" DESTDIR="$H/pkg2" "$ROOT/bin/install" --skip-build --non-interactive --no-core --prefix /usr --desktop "${d%%:*}" >/dev/null 2>&1
    check "${d%%:*} package layout" test -f "$H/pkg2/${d#*:}"
done

echo "== uninstall"
fresh_env un
install --desktop waybar >/dev/null 2>&1
mkdir -p "$H/home/.config/ytm-rs" "$H/home/.local/share/ytm-rs"
echo "secret" >"$H/home/.config/ytm-rs/auth.json"; echo "db" >"$H/home/.local/share/ytm-rs/cache.db"
echo "# edited by me" >>"$H/home/.config/ytm-rs/waybar/ytm-rs.style.css"
"${ENVV[@]}" "$ROOT/bin/uninstall" --dry-run --non-interactive >/dev/null 2>&1
check "dry-run uninstall removes nothing" test -x "$H/home/.local/bin/ytm-rs"
"${ENVV[@]}" "$ROOT/bin/uninstall" --desktop waybar --non-interactive >/dev/null 2>&1
check "--desktop waybar keeps the core" test -x "$H/home/.local/bin/ytm-rs"
check "unmodified integration file removed" test ! -e "$H/home/.config/ytm-rs/waybar/ytm-rs.module.jsonc"
check "user-modified file kept when non-interactive" test -f "$H/home/.config/ytm-rs/waybar/ytm-rs.style.css"
"${ENVV[@]}" "$ROOT/bin/uninstall" --non-interactive >/dev/null 2>&1
check "core binary removed" test ! -e "$H/home/.local/bin/ytm-rs"
check "desktop entry removed" test ! -e "$H/home/.local/share/applications/ytm-rs.desktop"
check "credentials preserved" test -f "$H/home/.config/ytm-rs/auth.json"
check "library preserved" test -f "$H/home/.local/share/ytm-rs/cache.db"
"${ENVV[@]}" "$ROOT/bin/uninstall" --non-interactive >/dev/null 2>&1; [ $? -eq 0 ] && ok "second uninstall is a no-op" || bad "second uninstall failed"

echo "== rollback restores own files when the install fails midway"
fresh_env rb
install --desktop none >/dev/null 2>&1
echo "old-binary" >"$H/home/.local/bin/ytm-rs"; chmod +x "$H/home/.local/bin/ytm-rs"
# A directory where the desktop entry should be makes the commit fail after the binary was replaced.
rm -f "$H/home/.local/share/applications/ytm-rs.desktop"; mkdir "$H/home/.local/share/applications/ytm-rs.desktop"
install --desktop none >/dev/null 2>&1; rc=$?
[ $rc -ne 0 ] && ok "install fails" || bad "install should have failed"
[ "$(cat "$H/home/.local/bin/ytm-rs")" = "old-binary" ] && ok "previous binary restored" || bad "binary not restored"

echo "== lock prevents concurrent installs"
fresh_env lock
mkdir -p "$H/home/.local/state/ytm-rs"
( exec 9>"$H/home/.local/state/ytm-rs/install.lock"; flock -n 9 && sleep 3 ) &
holder=$!; sleep 0.4
install --desktop none >"$H/out.txt" 2>&1; rc=$?
[ $rc -eq 1 ] && grep -q "another ytm-rs" "$H/out.txt" && ok "second installer refuses" || bad "lock not honoured (rc=$rc)"
kill "$holder" 2>/dev/null; wait "$holder" 2>/dev/null

echo
echo "installer tests: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
