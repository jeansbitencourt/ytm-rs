# Support matrix

"Tested" means exercised on a real session. Container, mock and private-bus tests are listed separately
and **do not count** as support. Versions below are targets, not certifications.

| Environment | Integration | Tested on a real session? | What was verified without one |
|---|---|---|---|
| Omarchy 4.5 (Hyprland + Quickshell) | original plugin `jeansbitencourt.ytm-rs` | Detection and `bin/install --doctor/--dry-run` on a real Omarchy 4.5 session. The plugin was **not** reinstalled or reloaded by this work | plugin files byte-identical to `main` (moved to `applets/omarchy`), click contract frozen in `tests/installer/run.sh` |
| Hyprland / sway + Waybar | `applets/waybar` snippets | No Waybar here | `ctl waybar` JSON (incl. `class`/`alt`), stale handling, installer never touches Waybar config |
| GNOME Shell 51 (Ubuntu 26.10) | `applets/gnome` extension | **Yes** — owner tested with a ZIP from `pack --test-shell-version 51`: extension appeared and worked; popup controls worked with the TUI open; “Open YTM-RS” opened from the popup button and `.desktop` icon after the terminal fallback fix. Owner also ran `./bin/install --desktop gnome --activate` with 51 in metadata without error; functional session behavior was validated via the ZIP | node shell stubs and D-Bus client tests |
| KDE Plasma 6 (Fedora KDE, Kubuntu) | `applets/kde` plasmoid | **No** | pure-logic node tests, metadata/XML validity, package layout |
| COSMIC (Ubuntu 26.10, COSMIC 1.12.0) | `applets/cosmic` applet | **Yes** — owner reported applet visible in the panel applet list and TUI working | builds with libcosmic (rev pinned in `Cargo.toml`), protocol tests, D-Bus watcher vs a mock |
| SSH / TTY / other desktops | core only | core + MPRIS + CLI exercised under a private session bus | no panel file is ever written |

Status of the integrations in the installer: Omarchy and Waybar are not marked experimental; GNOME,
KDE and COSMIC are, and are never enabled without `--activate`.

## Known gaps

* No GNOME/KDE session, `playerctl`, `waybar`, `kpackagetool6`, `gnome-extensions`, `rpmbuild` or
  `dpkg-deb` was available on the build host. The owner tested GNOME Shell 51 on Ubuntu 26.10
  using a test ZIP and separately ran `./bin/install --desktop gnome --activate` with 51 in
  versioned metadata without error; the reported session behavior was validated with the ZIP.
  GNOME Shell 50 is declared in metadata by the owner's decision but is untested; versions 45–49
  and other distributions are also untested. KDE `kpackagetool6`
  flags and Plasma 6 QML module names remain unvalidated in real sessions. COSMIC was tested only on
  Ubuntu 26.10 with COSMIC 1.12.0; the applet appeared in the panel applet list and its TUI action
  worked, but package names installed for its build prerequisites were not reported. Covers appeared
  as blocks in the terminals tested (owner report; cause not isolated).
* DEB and RPM packaging is unexecuted.
* Per-desktop terminal argv is verified for `foot` only (`--help` checked); the other terminals follow
  their documented flags.
* Performance of the applets themselves (PSS with an applet loaded) is not measured.
* Focusing an existing TUI window is implemented only for Hyprland; elsewhere `launch` reports
  `AlreadyOpen` or opens a window.
