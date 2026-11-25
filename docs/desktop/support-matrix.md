# Support matrix

"Tested" means exercised on a real session. Container, mock and private-bus tests are listed separately
and **do not count** as support. Versions below are targets, not certifications.

| Environment | Integration | Tested on a real session? | What was verified without one |
|---|---|---|---|
| Omarchy 4.5 (Hyprland + Quickshell) | original plugin `jeansbitencourt.ytm-rs` | Detection and `bin/install --doctor/--dry-run` on a real Omarchy 4.5 session. The plugin was **not** reinstalled or reloaded by this work | plugin files byte-identical to `main` (moved to `applets/omarchy`), click contract frozen in `tests/installer/run.sh` |
| Hyprland / sway + Waybar | `applets/waybar` snippets | No Waybar here | `ctl waybar` JSON (incl. `class`/`alt`), stale handling, installer never touches Waybar config |
| GNOME (Ubuntu, Fedora) | `applets/gnome` extension | **No** | client logic against a fake daemon under `gjs`; shell-stub tests under node |
| KDE Plasma 6 (Fedora KDE, Kubuntu) | `applets/kde` plasmoid | **No** | pure-logic node tests, metadata/XML validity, package layout |
| COSMIC (Pop!_OS) | `applets/cosmic` applet | **No** | builds with libcosmic (rev pinned in `Cargo.toml`), protocol tests, D-Bus watcher vs a mock |
| SSH / TTY / other desktops | core only | core + MPRIS + CLI exercised under a private session bus | no panel file is ever written |

Status of the integrations in the installer: Omarchy and Waybar are not marked experimental; GNOME,
KDE and COSMIC are, and are never enabled without `--activate`.

## Known gaps

* No GNOME/KDE/COSMIC session, Ubuntu/Fedora/Pop!_OS machine, `playerctl`, `waybar`, `kpackagetool6`,
  `gnome-extensions`, `rpmbuild` or `dpkg-deb` was available. The KDE `kpackagetool6` flags, Plasma 6
  QML module names, the GNOME Shell API usage and COSMIC's per-user applet discovery are from
  documentation/memory and must be validated on real systems.
* DEB and RPM packaging is unexecuted.
* Per-desktop terminal argv is verified for `foot` only (`--help` checked); the other terminals follow
  their documented flags.
* Performance of the applets themselves (PSS with an applet loaded) is not measured.
* Focusing an existing TUI window is implemented only for Hyprland; elsewhere `launch` reports
  `AlreadyOpen` or opens a window.
