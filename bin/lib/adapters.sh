# shellcheck shell=bash
# shellcheck disable=SC2034  # globals are consumed by the scripts that source this file
# Per-desktop integration adapters. Every adapter provides:
#   adapter_NAME_plan        append human readable steps with plan_add
#   adapter_NAME_install     copy files (atomic, journaled); return non-zero if it cannot be installed
#   adapter_NAME_activate    only through an official, idempotent mechanism; never edits panel configs
#   adapter_NAME_deactivate  used by uninstall before the recorded files are removed
# Result flags are written to the INT_* variables and recorded in the manifest.

ADAPTERS="omarchy waybar gnome kde cosmic none"
EXPERIMENTAL_ADAPTERS="gnome kde cosmic"

GNOME_UUID="ytm-rs@jeansbitencourt.github.io"
KDE_ID="io.github.jeansbitencourt.ytmrs"
COSMIC_APPID="io.github.jeansbitencourt.YtmRsApplet"
OMARCHY_PLUGIN_ID="jeansbitencourt.ytm-rs"

PLAN=()
plan_add() { PLAN+=("$*"); }

is_experimental() { case " $EXPERIMENTAL_ADAPTERS " in *" $1 "*) return 0 ;; esac; return 1; }
valid_adapter() { case " $ADAPTERS " in *" $1 "*) return 0 ;; esac; return 1; }

reset_flags() {
    INT_INSTALLED=0; INT_REGISTERED=0; INT_ENABLED=0; INT_PANEL=0; INT_RELOGIN=0; INT_MANUAL=0
}

# Activation policy. `--activate` always tries; `--no-activate` never; the default activates
# only integrations that have been validated on a real desktop (currently none of the experimental ones).
should_activate() { # adapter
    [ -n "$DESTDIR" ] && return 1
    case "$ACTIVATE" in
        yes) return 0 ;;
        no) return 1 ;;
        *) is_experimental "$1" && return 1; return 0 ;;
    esac
}

# The session must really be the integration's desktop for activation to make sense.
session_matches() { # adapter
    case "$1" in
        omarchy) [ "$DET_INTEGRATION" = omarchy ] ;;
        gnome | kde | cosmic) [ "$DET_DESKTOP" = "$1" ] ;;
        *) return 1 ;;
    esac
}

# Copy every file of SRC into DST, recording files and the dedicated directory.
install_tree() { # integration src dst
    local integration="$1" src="$2" dst="$3" f rel
    [ -d "$src" ] || die "missing integration sources: $src"
    while IFS= read -r f; do
        rel="${f#"$src"/}"
        commit_file "$f" "$dst/$rel" 644
        mf_record_file "$integration" "$dst/$rel"
    done < <(find "$src" -type f | sort)
    mf_record_dir "$integration" "$dst"
}

record_installed_tree() { # integration dir  (files created by an official tool)
    local integration="$1" dir="$2" f
    [ -d "$(dest "$dir")" ] || return 0
    while IFS= read -r f; do
        mf_record_file "$integration" "${f#"$DESTDIR"}"
    done < <(find "$(dest "$dir")" -type f | sort)
    mf_record_dir "$integration" "$dir"
}

# --- none -----------------------------------------------------------------------------------
adapter_none_plan() { plan_add "no desktop integration: core, CLI, TUI and MPRIS only (no panel files are touched)"; }
adapter_none_install() { return 0; }
adapter_none_activate() { return 0; }
adapter_none_deactivate() { return 0; }

# --- omarchy --------------------------------------------------------------------------------
# With DESTDIR (package builds) integrations go to system locations instead of the user's home.
omarchy_plugin_dir() {
    if [ -n "$DESTDIR" ]; then printf '%s/share/ytm-rs/omarchy/%s' "$PREFIX" "$OMARCHY_PLUGIN_ID"
    else printf '%s/omarchy/plugins/%s' "$XDG_CONFIG" "$OMARCHY_PLUGIN_ID"; fi
}

adapter_omarchy_plan() {
    plan_add "Omarchy: copy bar plugin $OMARCHY_PLUGIN_ID to $(omarchy_plugin_dir) (same id: existing installs are upgraded in place)"
    plan_add "Omarchy: rescan plugins with 'omarchy-shell shell rescanPlugins' when this is the active session"
}
adapter_omarchy_install() {
    install_tree omarchy "$ROOT/applets/omarchy/$OMARCHY_PLUGIN_ID" "$(omarchy_plugin_dir)"
    INT_INSTALLED=1; INT_REGISTERED=1
}
adapter_omarchy_activate() {
    if ! session_matches omarchy; then note "Omarchy: session is not active, plugin registered only"; return 0; fi
    if have omarchy-shell && omarchy-shell shell rescanPlugins >/dev/null 2>&1; then
        INT_ENABLED=1
        pending "Omarchy: if the widget is not on your bar, enable \"YouTube Music (YTM-RS)\" in the bar settings (your bar layout was not changed)."
    else
        INT_MANUAL=1
        pending "Omarchy: run 'omarchy-shell shell rescanPlugins' (or restart the shell) to load the plugin."
    fi
}
adapter_omarchy_deactivate() { :; }

# --- waybar ---------------------------------------------------------------------------------
waybar_dir() {
    if [ -n "$DESTDIR" ]; then printf '%s/share/ytm-rs/waybar' "$PREFIX"
    else printf '%s/ytm-rs/waybar' "$XDG_CONFIG"; fi
}

adapter_waybar_plan() {
    plan_add "Waybar: copy ytm-rs.module.jsonc and ytm-rs.style.css to $(waybar_dir) (your Waybar config and CSS are never edited)"
}
adapter_waybar_install() {
    install_tree waybar "$ROOT/applets/waybar" "$(waybar_dir)"
    INT_INSTALLED=1; INT_REGISTERED=1
}
adapter_waybar_activate() {
    INT_MANUAL=1
    pending "Waybar: merge $(waybar_dir)/ytm-rs.module.jsonc into your Waybar config, add \"custom/ytm-rs\" to a modules list, then run 'pkill -SIGUSR2 waybar'."
}
adapter_waybar_deactivate() { :; }

# --- gnome ----------------------------------------------------------------------------------
gnome_ext_dir() {
    if [ -n "$DESTDIR" ]; then printf '%s/share/gnome-shell/extensions/%s' "$PREFIX" "$GNOME_UUID"
    else printf '%s/gnome-shell/extensions/%s' "$XDG_DATA" "$GNOME_UUID"; fi
}

gnome_shell_major() { gnome-shell --version 2>/dev/null | sed -n 's/[^0-9]*\([0-9][0-9]*\).*/\1/p' | head -n1; }

adapter_gnome_plan() {
    plan_add "GNOME (experimental): install extension $GNOME_UUID to $(gnome_ext_dir)"
    plan_add "GNOME: enable it with 'gnome-extensions enable' only with --activate; a new extension may need a re-login on Wayland"
}
adapter_gnome_install() {
    if [ -n "$DESTDIR" ]; then
        : # package build: the builder's Shell version says nothing about the target system
    elif have gnome-shell; then
        local major list
        major="$(gnome_shell_major)"
        list="$(sed -n 's/.*"shell-version" *: *\[\(.*\)\].*/\1/p' "$ROOT/applets/gnome/metadata.json" | tr -d ' "')"
        case ",$list," in
            *",$major,"*) ;;
            *) INCOMPAT="GNOME Shell $major is not in the extension's tested list ($list); not installing it"; return 1 ;;
        esac
    else
        warn "gnome-shell not found: cannot verify the Shell version"
    fi
    local zip=""
    if have gnome-extensions && (cd "$ROOT/applets/gnome" && ./build.sh pack >/dev/null 2>&1); then
        zip="$ROOT/applets/gnome/dist/$GNOME_UUID.shell-extension.zip"
    fi
    if [ -n "$zip" ] && [ -f "$zip" ] && [ -z "$DESTDIR" ]; then
        gnome-extensions install --force "$zip" || { INCOMPAT="gnome-extensions install failed"; return 1; }
        record_installed_tree gnome "$(gnome_ext_dir)"
    else
        local stage
        stage="$(mktemp -d)"
        (cd "$ROOT/applets/gnome" && cp metadata.json extension.js lib.js client.js cover.js stylesheet.css "$stage/")
        install_tree gnome "$stage" "$(gnome_ext_dir)"
        rm -rf "$stage"
    fi
    INT_INSTALLED=1; INT_REGISTERED=1
}
adapter_gnome_activate() {
    if ! session_matches gnome; then note "GNOME: session is not active, extension registered only"; return 0; fi
    have gnome-extensions || { INT_MANUAL=1; pending "GNOME: enable the extension in the Extensions app."; return 0; }
    if gnome-extensions info "$GNOME_UUID" >/dev/null 2>&1 && gnome-extensions enable "$GNOME_UUID" 2>/dev/null; then
        INT_ENABLED=1
    else
        INT_RELOGIN=1; INT_MANUAL=1
        pending "GNOME: log out and back in (the Shell has not discovered the new extension), then run: gnome-extensions enable $GNOME_UUID"
    fi
}
adapter_gnome_deactivate() {
    have gnome-shell || return 0
    have gnome-extensions || return 0
    gnome-extensions disable "$GNOME_UUID" >/dev/null 2>&1 || true
}

# --- kde ------------------------------------------------------------------------------------
kde_plasmoid_dir() {
    if [ -n "$DESTDIR" ]; then printf '%s/share/plasma/plasmoids/%s' "$PREFIX" "$KDE_ID"
    else printf '%s/plasma/plasmoids/%s' "$XDG_DATA" "$KDE_ID"; fi
}

adapter_kde_plan() {
    plan_add "KDE Plasma 6 (experimental): install plasmoid $KDE_ID (kpackagetool6 --type Plasma/Applet, or $(kde_plasmoid_dir))"
    plan_add "KDE: the widget appears in the widget picker; adding it to a panel is manual (plasmashell config is never edited)"
}
adapter_kde_install() {
    if [ -z "$DESTDIR" ] && have plasmashell; then
        local major
        major="$(plasmashell --version 2>/dev/null | sed -n 's/[^0-9]*\([0-9][0-9]*\)\..*/\1/p' | head -n1)"
        if [ -n "$major" ] && [ "$major" -lt 6 ]; then INCOMPAT="Plasma $major detected; the plasmoid needs Plasma 6"; return 1; fi
    fi
    local pkg=""
    if have kpackagetool6 && [ -z "$DESTDIR" ] && (cd "$ROOT/applets/kde" && ./build.sh >/dev/null 2>&1); then
        pkg="$ROOT/applets/kde/dist/ytm-rs.plasmoid"
    fi
    if [ -n "$pkg" ] && [ -f "$pkg" ]; then
        if kpackagetool6 --type Plasma/Applet --list 2>/dev/null | grep -q "$KDE_ID"; then
            kpackagetool6 --type Plasma/Applet --upgrade "$pkg" >/dev/null || { INCOMPAT="kpackagetool6 --upgrade failed"; return 1; }
        else
            kpackagetool6 --type Plasma/Applet --install "$pkg" >/dev/null || { INCOMPAT="kpackagetool6 --install failed"; return 1; }
        fi
        record_installed_tree kde "$(kde_plasmoid_dir)"
    else
        install_tree kde "$ROOT/applets/kde/package" "$(kde_plasmoid_dir)"
    fi
    INT_INSTALLED=1; INT_REGISTERED=1
}
adapter_kde_activate() {
    INT_MANUAL=1
    pending "KDE: right-click your panel > Add Widgets > search \"YTM-RS\" (plasmashell is not restarted or reconfigured automatically)."
}
adapter_kde_deactivate() {
    have kpackagetool6 || return 0
    kpackagetool6 --type Plasma/Applet --remove "$KDE_ID" >/dev/null 2>&1 || true
}

# --- cosmic ---------------------------------------------------------------------------------
COSMIC_BIN_NAME="ytm-rs-cosmic"
COSMIC_BUILD_PKG_CONFIG_MODULES=(xkbcommon)
COSMIC_MISSING_PKG_CONFIG=0
COSMIC_MISSING_MODULES=()
COSMIC_MISSING_ITEMS=()
COSMIC_BUILD_REQUIRED=0

cosmic_target_dir() {
    if [ -n "${CARGO_TARGET_DIR:-}" ]; then
        case "$CARGO_TARGET_DIR" in
            /*) printf '%s' "$CARGO_TARGET_DIR" ;;
            *) printf '%s/%s' "$ROOT/applets/cosmic" "$CARGO_TARGET_DIR" ;;
        esac
    else
        printf '%s/applets/cosmic/target' "$ROOT"
    fi
}

cosmic_default_bin() { printf '%s/release/%s' "$(cosmic_target_dir)" "$COSMIC_BIN_NAME"; }

cosmic_check_build_dependencies() {
    COSMIC_MISSING_PKG_CONFIG=0
    COSMIC_MISSING_MODULES=()
    COSMIC_MISSING_ITEMS=()

    if ! have pkg-config; then
        COSMIC_MISSING_PKG_CONFIG=1
        COSMIC_MISSING_ITEMS+=("pkg-config (build tool)")
        COSMIC_MISSING_MODULES=("${COSMIC_BUILD_PKG_CONFIG_MODULES[@]}")
        local module
        for module in "${COSMIC_MISSING_MODULES[@]}"; do
            COSMIC_MISSING_ITEMS+=("$module (pkg-config module)")
        done
        return 0
    fi

    local module
    for module in "${COSMIC_BUILD_PKG_CONFIG_MODULES[@]}"; do
        if ! pkg-config --exists "$module"; then
            COSMIC_MISSING_MODULES+=("$module")
            COSMIC_MISSING_ITEMS+=("$module (pkg-config module)")
        fi
    done
}

cosmic_package_for_module() { # package manager, pkg-config module
    case "$1:$2" in
        pacman:xkbcommon) printf '%s' libxkbcommon ;;
        apt:xkbcommon) printf '%s' libxkbcommon-dev ;;
        dnf:xkbcommon) printf '%s' libxkbcommon-devel ;;
        zypper:xkbcommon) printf '%s' libxkbcommon-devel ;;
        *) return 1 ;;
    esac
}

cosmic_missing_packages() {
    COSMIC_MISSING_PACKAGES=()
    local package module candidate
    if [ "$COSMIC_MISSING_PKG_CONFIG" = 1 ]; then
        case "$PKG_MANAGER" in
            pacman) package=pkgconf ;;
            apt) package=pkgconf ;;
            dnf) package=pkgconf-pkg-config ;;
            zypper) package="pkg-config" ;;
            *) package="pkg-config" ;;
        esac
        COSMIC_MISSING_PACKAGES+=("$package")
    fi
    for module in "${COSMIC_MISSING_MODULES[@]}"; do
        package="$(cosmic_package_for_module "$PKG_MANAGER" "$module" 2>/dev/null || true)"
        [ -n "$package" ] || continue
        candidate=""
        for candidate in "${COSMIC_MISSING_PACKAGES[@]+"${COSMIC_MISSING_PACKAGES[@]}"}"; do
            if [ "$candidate" = "$package" ]; then break; fi
        done
        [ "$candidate" = "$package" ] || COSMIC_MISSING_PACKAGES+=("$package")
    done
}

cosmic_install_hint() {
    cosmic_missing_packages
    case "$PKG_MANAGER" in
        pacman) printf 'sudo pacman -S --needed %s' "${COSMIC_MISSING_PACKAGES[*]}" ;;
        apt) printf 'sudo apt install %s' "${COSMIC_MISSING_PACKAGES[*]}" ;;
        dnf) printf 'sudo dnf install %s' "${COSMIC_MISSING_PACKAGES[*]}" ;;
        zypper) printf 'sudo zypper install %s' "${COSMIC_MISSING_PACKAGES[*]}" ;;
        *) printf 'install the pkg-config tool and xkbcommon development files with your package manager' ;;
    esac
}

cosmic_package_verification_note() {
    case "$PKG_MANAGER:$DISTRO_ID:$DISTRO_VERSION" in
        apt:debian:13) printf '%s' 'Package names verified on Debian 13 (Trixie).' ;;
        dnf:fedora:45) printf '%s' 'Package names verified on Fedora 45.' ;;
        apt:*) printf 'Package names are not verified for %s%s.' "$DISTRO_ID" "${DISTRO_VERSION:+ $DISTRO_VERSION}" ;;
        dnf:*) printf 'Package names are not verified for %s%s.' "$DISTRO_ID" "${DISTRO_VERSION:+ $DISTRO_VERSION}" ;;
        zypper:*) printf 'Package names are not verified for %s%s.' "$DISTRO_ID" "${DISTRO_VERSION:+ $DISTRO_VERSION}" ;;
        *) return 0 ;;
    esac
}

cosmic_missing_summary() {
    printf '%s' "${COSMIC_MISSING_ITEMS[*]}"
}

cosmic_check_preflight() {
    COSMIC_BUILD_REQUIRED=0
    COSMIC_MISSING_PKG_CONFIG=0
    COSMIC_MISSING_MODULES=()
    COSMIC_MISSING_ITEMS=()
    if [ -n "${YTM_COSMIC_BIN:-}" ]; then
        : # an explicit but invalid path will be reported by adapter_cosmic_install
    elif [ ! -x "$(cosmic_default_bin)" ]; then
        COSMIC_BUILD_REQUIRED=1
    fi

    # --doctor always diagnoses build prerequisites; an ordinary install only needs them when it
    # will compile the applet (a supplied or previously built binary does not need a compiler).
    if [ "$DOCTOR" = 1 ] || [ "$COSMIC_BUILD_REQUIRED" = 1 ]; then
        cosmic_check_build_dependencies
    else
        COSMIC_MISSING_PKG_CONFIG=0
        COSMIC_MISSING_MODULES=()
        COSMIC_MISSING_ITEMS=()
    fi
}

adapter_cosmic_plan() {
    plan_add "COSMIC (experimental): build the separate applet crate (applets/cosmic, own lockfile) and install $BINDIR/$COSMIC_BIN_NAME"
    plan_add "COSMIC: install desktop entry + icon (NoDisplay, X-CosmicApplet); adding it to the panel is manual"
}
adapter_cosmic_install() {
    local bin
    bin="$(cosmic_default_bin)"
    if [ -n "${YTM_COSMIC_BIN:-}" ]; then
        bin="$YTM_COSMIC_BIN"
        [ -x "$bin" ] || { INCOMPAT="YTM_COSMIC_BIN is not an executable file: $bin"; return 1; }
    fi
    if [ ! -x "$bin" ]; then
        if [ "${#COSMIC_MISSING_MODULES[@]}" -gt 0 ] || [ "$COSMIC_MISSING_PKG_CONFIG" = 1 ]; then
            INCOMPAT="missing COSMIC build dependencies: $(cosmic_missing_summary); suggested command: $(cosmic_install_hint). $(cosmic_package_verification_note)"
            return 1
        fi
        have cargo || { INCOMPAT="cargo is needed to build the COSMIC applet"; return 1; }
        (cd "$ROOT/applets/cosmic" && cargo build --release --locked) \
            || { INCOMPAT="building the COSMIC applet failed (libcosmic system libraries missing?)"; return 1; }
        [ -x "$bin" ] || { INCOMPAT="cargo build completed but the COSMIC applet was not found at $bin"; return 1; }
    fi
    commit_file "$bin" "$BINDIR/$COSMIC_BIN_NAME" 755; mf_record_file cosmic "$BINDIR/$COSMIC_BIN_NAME"
    local stage; stage="$(mktemp -d)"
    local exec_path="$COSMIC_BIN_NAME"
    [ -z "$DESTDIR" ] && exec_path="$BINDIR/$COSMIC_BIN_NAME"
    sed "s|^Exec=.*|Exec=$exec_path|" "$ROOT/applets/cosmic/data/$COSMIC_APPID.desktop" >"$stage/app.desktop"
    commit_file "$stage/app.desktop" "$APPDIR/$COSMIC_APPID.desktop" 644; mf_record_file cosmic "$APPDIR/$COSMIC_APPID.desktop"
    rm -rf "$stage"
    local icon="$ROOT/applets/cosmic/data/icons/$COSMIC_APPID-symbolic.svg"
    commit_file "$icon" "$ICONDIR/$COSMIC_APPID.svg" 644; mf_record_file cosmic "$ICONDIR/$COSMIC_APPID.svg"
    commit_file "$icon" "$DATADIR/icons/hicolor/symbolic/apps/$COSMIC_APPID-symbolic.svg" 644
    mf_record_file cosmic "$DATADIR/icons/hicolor/symbolic/apps/$COSMIC_APPID-symbolic.svg"
    INT_INSTALLED=1; INT_REGISTERED=1
}
adapter_cosmic_activate() {
    INT_MANUAL=1
    pending "COSMIC: open Settings > Desktop > Panel (or Dock) > Applets and add \"YTM-RS\". Per-user discovery of the applet by the panel is not yet validated on a real COSMIC session."
}
adapter_cosmic_deactivate() { :; }
