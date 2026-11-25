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
* Omarchy: `~/.config/omarchy/plugins/jeansbitencourt.ytm-rs/` (same id; upgrades in place, foreign files kept).
* Waybar: `~/.config/ytm-rs/waybar/`. GNOME: `~/.local/share/gnome-shell/extensions/ytm-rs@jeansbitencourt.github.io/`.
  KDE: `kpackagetool6` or `~/.local/share/plasma/plasmoids/io.github.jeansbitencourt.ytmrs/`.
  COSMIC: `~/.local/bin/ytm-rs-cosmic` + desktop entry + icon.
* State: `~/.local/state/ytm-rs/install-manifest.json`, `install.lock`, `backups/`.

## Uninstall

Removes only what the manifest lists. Files modified after installation are kept unless confirmed
(or `--yes`). `--desktop X` removes only that integration. Library, config, cache, credentials and a
running daemon are never touched. Files under `/usr` are left to the package manager.
