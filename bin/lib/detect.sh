# shellcheck shell=bash
# shellcheck disable=SC2034  # globals are consumed by the scripts that source this file
# Distribution and session detection. The Rust implementation (src/desktop/detect.rs) follows the
# same rules; both are validated against tests/fixtures/detection.tsv.

detect_distro() {
    DISTRO_ID="unknown"; DISTRO_LIKE=""; DISTRO_VERSION=""
    if [ -r /etc/os-release ]; then
        # shellcheck disable=SC1091
        DISTRO_ID="$(. /etc/os-release && printf '%s' "${ID:-unknown}")"
        DISTRO_LIKE="$(. /etc/os-release && printf '%s' "${ID_LIKE:-}")"
        DISTRO_VERSION="$(. /etc/os-release && printf '%s' "${VERSION_ID:-}")"
    fi
    ARCH="$(uname -m)"
    PKG_MANAGER="none"
    local pm
    for pm in pacman apt-get dnf zypper; do
        if have "$pm"; then PKG_MANAGER="${pm%-get}"; break; fi
    done
}

# Processes of the current user only. YTM_INSTALL_FAKE_PROCS (comma separated) replaces /proc in tests.
proc_running() {
    local name="$1" d comm
    if [ -n "${YTM_INSTALL_FAKE_PROCS+x}" ]; then
        case ",$YTM_INSTALL_FAKE_PROCS," in *",$name,"*) return 0 ;; esac
        return 1
    fi
    for d in /proc/[0-9]*; do
        [ -O "$d" ] || continue
        comm="$(cat "$d/comm" 2>/dev/null || true)"
        [ "$comm" = "$name" ] && return 0
    done
    return 1
}

omarchy_shell_running() {
    local d comm
    if [ -n "${YTM_INSTALL_FAKE_PROCS+x}" ]; then
        proc_running omarchy-shell
        return
    fi
    for d in /proc/[0-9]*; do
        [ -O "$d" ] || continue
        comm="$(cat "$d/comm" 2>/dev/null || true)"
        if [ "$comm" = "quickshell" ] && tr '\0' ' ' <"$d/cmdline" 2>/dev/null | grep -qi omarchy; then
            return 0
        fi
    done
    return 1
}

# Echoes: gnome|kde|cosmic|hyprland|other|"" (empty = no evidence)
classify_token() {
    local t="${1,,}"
    case "$t" in
        "" | ubuntu | pop | fedora | default | x-generic) echo "" ;;
        gnome | gnome-xorg | gnome-wayland | gnome-classic | gnome-flashback) echo gnome ;;
        kde | plasma | plasmax11 | plasmawayland | plasma-wayland) echo kde ;;
        cosmic) echo cosmic ;;
        hyprland | omarchy) echo hyprland ;;
        x-cinnamon | cinnamon | xfce | mate | lxqt | lxde | budgie | pantheon | deepin | unity | \
        sway | niri | river | i3 | bspwm | enlightenment | openbox | awesome | qtile | labwc | wayfire) echo other ;;
        *) echo "" ;;
    esac
}

# Sets DET_DESKTOP DET_SESSION DET_OMARCHY DET_WAYBAR DET_INTEGRATION and DET_REASONS (array).
detect_session() {
    DET_REASONS=()
    local cur="${XDG_CURRENT_DESKTOP:-}" sdesk="${XDG_SESSION_DESKTOP:-}" dsess="${DESKTOP_SESSION:-}"
    local stype="${XDG_SESSION_TYPE:-}"
    local wayland=0 display=0 ssh=0 hypr=0 hint=0
    if [ -n "${WAYLAND_DISPLAY:-}" ]; then wayland=1; fi
    if [ -n "${DISPLAY:-}" ]; then display=1; fi
    if [ -n "${SSH_CONNECTION:-}" ] || [ -n "${SSH_TTY:-}" ]; then ssh=1; fi
    if [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]; then hypr=1; fi
    if [ -n "$cur" ] || [ -n "$sdesk" ] || [ -n "$dsess" ] || [ "$hypr" = 1 ]; then hint=1; fi

    case "${stype,,}" in
        wayland) DET_SESSION=wayland ;;
        x11) DET_SESSION=x11 ;;
        tty) DET_SESSION="tty" ;;
        *) DET_SESSION=unknown ;;
    esac
    if [ "$wayland" = 1 ]; then DET_SESSION=wayland; fi
    if [ "$wayland" = 0 ] && [ "$display" = 1 ] && [ "${stype,,}" != wayland ]; then DET_SESSION=x11; fi

    local families=() src tok fam f seen
    for src in "$cur" "$sdesk" "$dsess"; do
        local toks=()
        IFS=':' read -r -a toks <<<"$src"
        for tok in "${toks[@]+"${toks[@]}"}"; do
            fam="$(classify_token "$tok")"
            [ -n "$fam" ] || continue
            seen=0
            for f in "${families[@]+"${families[@]}"}"; do if [ "$f" = "$fam" ]; then seen=1; fi; done
            if [ "$seen" = 0 ]; then families+=("$fam"); fi
        done
    done
    if [ "$hypr" = 1 ]; then
        seen=0
        for f in "${families[@]+"${families[@]}"}"; do if [ "$f" = hyprland ]; then seen=1; fi; done
        if [ "$seen" = 0 ]; then families+=(hyprland); fi
    fi

    local has_display=0 graphical=0
    if [ "$wayland" = 1 ] || [ "$display" = 1 ]; then has_display=1; fi
    if [ "$has_display" = 1 ] && ! { [ "$ssh" = 1 ] && [ "$hint" = 0 ]; }; then graphical=1; fi

    if [ "$graphical" = 0 ]; then
        DET_DESKTOP=headless
        DET_REASONS+=("no verifiable graphical session (no display, or SSH without a desktop)")
    else
        local distinct=("${families[@]+"${families[@]}"}")
        for f in "${families[@]+"${families[@]}"}"; do
            if [ "$f" = other ]; then distinct=(other); fi
        done
        case "${#distinct[@]}" in
            0) DET_DESKTOP=other; DET_REASONS+=("graphical session without a recognisable desktop token") ;;
            1) DET_DESKTOP="${distinct[0]}" ;;
            *) DET_DESKTOP=ambiguous; DET_REASONS+=("conflicting desktop evidence: ${families[*]}") ;;
        esac
    fi

    DET_OMARCHY=0
    if [ "$DET_DESKTOP" = hyprland ]; then
        if [ "${dsess,,}" = omarchy ] || [ "${sdesk,,}" = omarchy ] || omarchy_shell_running; then
            DET_OMARCHY=1
            DET_REASONS+=("Hyprland session with Omarchy evidence")
        fi
    fi

    DET_WAYBAR=0
    case "$DET_DESKTOP" in hyprland | other) if proc_running waybar; then DET_WAYBAR=1; fi ;; esac

    DET_INTEGRATION=none
    case "$DET_DESKTOP" in
        hyprland) if [ "$DET_OMARCHY" = 1 ]; then DET_INTEGRATION=omarchy
                  elif [ "$DET_WAYBAR" = 1 ]; then DET_INTEGRATION=waybar
                  else DET_REASONS+=("Hyprland without a supported bar: core + MPRIS only (Waybar available)"); fi ;;
        gnome) DET_INTEGRATION=gnome ;;
        kde) DET_INTEGRATION=kde ;;
        cosmic) DET_INTEGRATION=cosmic ;;
        other) if [ "$DET_WAYBAR" = 1 ]; then DET_INTEGRATION=waybar; fi ;;
    esac
}

dbus_session_available() {
    [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ] && return 0
    [ -S "${XDG_RUNTIME_DIR:-/nonexistent}/bus" ]
}

find_terminal() {
    local t
    for t in "${YTM_TERMINAL:-}" xdg-terminal-exec foot kitty ghostty alacritty wezterm konsole ptyxis kgx gnome-terminal cosmic-term x-terminal-emulator xterm; do
        [ -n "$t" ] || continue
        if have "$t"; then printf '%s' "$t"; return 0; fi
    done
    return 1
}

install_hint() {
    case "$PKG_MANAGER" in
        pacman) echo "sudo pacman -S --needed $*" ;;
        apt) echo "sudo apt install $*" ;;
        dnf) echo "sudo dnf install $*" ;;
        zypper) echo "sudo zypper install $*" ;;
        *) echo "install with your package manager: $*" ;;
    esac
}
