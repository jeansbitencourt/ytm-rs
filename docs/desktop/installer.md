# Installer

```sh
bin/install [--desktop auto|omarchy|waybar|gnome|kde|cosmic|none] [--dry-run] [--doctor]
            [--activate|--no-activate] [--non-interactive] [--json] [--prefix DIR] [--skip-build] [--no-core]
bin/uninstall [--desktop NAME] [--dry-run] [--yes] [--non-interactive] [--json]
```

## Detection (two layers)

1. **Distribution** (`/etc/os-release`, package manager, `uname -m`): only used for dependency hints.
2. **Session**: `XDG_CURRENT_DESKTOP` (colon separated, case-insensitive), `XDG_SESSION_DESKTOP`,
   `DESKTOP_SESSION`, `XDG_SESSION_TYPE`, `HYPRLAND_INSTANCE_SIGNATURE`, display variables, SSH, and
   processes owned by the current user (`waybar`, an Omarchy `quickshell`).

| Evidence | Integration |
|---|---|
| Hyprland + `DESKTOP_SESSION=omarchy` or an Omarchy shell running | omarchy |
| COSMIC / KDE / GNOME (incl. `ubuntu:GNOME`) | cosmic / kde / gnome |
| Waybar running, no Omarchy (Hyprland or another compositor) | waybar |
| Hyprland without a supported bar | none (Waybar offered) |
| SSH, TTY, no display | none |
| Conflicting evidence | none |

`~/.config/omarchy` alone is not evidence. Budgie/Unity/Cinnamon/XFCE… advertise `GNOME` next to their
own token and are treated as "other". `--desktop` wins over detection, but nothing is *activated* unless
the session really is that desktop. `bin/install --doctor` prints the evidence.

## Pipeline

parse → detect → plan → (dry-run / doctor stop here) → preflight → build core (never as root) → atomic,
journaled copy (backup of replaced own files) → register → activate if allowed → verify `--version` → write
manifest → summary. If anything fails before the commit, own files are restored. If only the integration
fails, the core stays and the exit code is 2.

Missing `mpv`/`yt-dlp` produce a warning with the matching `pacman`/`apt`/`dnf` command; **nothing is
installed for you, and no `sudo` is ever invoked**.

When `--desktop cosmic` needs to build the applet, preflight checks `pkg-config --exists xkbcommon`
(`xkbcommon.pc`, required by the pinned `smithay-client-toolkit` build). If it is missing, `--doctor`
prints the missing build prerequisite and a package-manager hint. A normal install keeps the core,
skips the COSMIC applet build, and exits `2`. An existing or supplied applet binary does not need
these build prerequisites; `--doctor` still reports them as rebuild prerequisites. The installer only
prints commands; it never runs them or invokes `sudo`.

| Distribution / verification scope | `pkg-config` command package | `xkbcommon.pc` package | Hint |
|---|---|---|---|
| Arch Linux (checked on the build host) | `pkgconf` | `libxkbcommon` | `sudo pacman -S --needed pkgconf libxkbcommon` |
| Debian 13 (Trixie, verified) | `pkgconf` | `libxkbcommon-dev` | `sudo apt install pkgconf libxkbcommon-dev` |
| Fedora 45 (verified) | `pkgconf-pkg-config` | `libxkbcommon-devel` | `sudo dnf install pkgconf-pkg-config libxkbcommon-devel` |
| Ubuntu 26.10 (real COSMIC session test; installed package names not reported) | **not verified** | **not verified** | **not verified** |
| Other apt / dnf releases | **not verified** | **not verified** | Check the packages for that release before installing. |
| zypper distributions | **not verified** | **not verified** | Check the packages for that distribution before installing. |

Arch packages were checked with `pacman -Q` and `pkg-config --exists xkbcommon`. Package names and
contents were checked against the official Debian Trixie [`pkgconf`](https://packages.debian.org/trixie/amd64/pkgconf/filelist)
and [`libxkbcommon-dev`](https://packages.debian.org/trixie/amd64/libxkbcommon-dev/filelist) file
lists, and Fedora 45 [`pkgconf-pkg-config`](https://packages.fedoraproject.org/pkgs/pkgconf/pkgconf-pkg-config/fedora-45.html)
and [`libxkbcommon-devel`](https://packages.fedoraproject.org/pkgs/libxkbcommon/libxkbcommon-devel/fedora-45.html)
package records. The apt/dnf names above are not verified for other releases.

## Result states (manifest and `--json`)

`installed`, `registered`, `enabled`, `added_to_panel`, `needs_relogin`, `manual_action_required`.
`added_to_panel` is never set true: no desktop offered a safe API, so adding the widget is manual.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | success (manual steps may be listed as `pending`) |
| 1 | fatal error |
| 2 | core installed, requested integration failed |
| 64 | invalid arguments |

## Files

* Core: `~/.local/bin/ytm-rs`, `applications/ytm-rs.desktop` (absolute `Exec` for per-user installs),
  `icons/hicolor/scalable/apps/ytm-rs.svg`.
  The desktop entry uses `ytm-rs launch` with `Terminal=false`: the command selects and opens a
  terminal itself, so the app menu does not need to wrap it in a second terminal.
* Omarchy: `~/.config/omarchy/plugins/jeansbitencourt.ytm-rs/` (same id; upgrades in place, foreign files kept).
* Waybar: `~/.config/ytm-rs/waybar/`. GNOME: `~/.local/share/gnome-shell/extensions/ytm-rs@jeansbitencourt.github.io/`.
  KDE: `kpackagetool6` or `~/.local/share/plasma/plasmoids/io.github.jeansbitencourt.ytmrs/`.
  COSMIC: `~/.local/bin/ytm-rs-cosmic` + desktop entry + icon.
* State: `~/.local/state/ytm-rs/install-manifest.json`, `install.lock`, `backups/`.

## Uninstall

Removes only what the manifest lists. Files modified after installation are kept unless confirmed
(or `--yes`). `--desktop X` removes only that integration. Library, config, cache, credentials and a
running daemon are never touched. Files under `/usr` are left to the package manager.
