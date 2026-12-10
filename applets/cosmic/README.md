# YTM-RS COSMIC applet (EXPERIMENTAL)

> **Status: experimental. A real-session test was reported on Ubuntu 26.10 with COSMIC 1.12.0.** Read "What has and has not been validated" below before relying on any of this.

Native panel applet for COSMIC (Pop!_OS), written with `libcosmic`. It only talks to the YTM-RS daemon over the D-Bus session bus (private API plus MPRIS, see `docs/desktop/dbus-api.md`). It does not run MPV and does not touch cookies or authentication.

- Panel button with a symbolic icon per state: offline, idle, buffering, playing, paused, error. The tooltip shows the state and the current track.
- Popup: cover, title, artist, album, progress, previous / play-pause / next, favorite, volume slider, open TUI, stop. The progress bar is a seek slider only when the daemon advertises the `seek` capability.
- Offline: shows the offline state and "Open TUI", which runs `ytm-rs launch` (argv, no shell). That does not start playback.
- Metadata is untrusted: it is truncated and rendered as plain text. Covers are fetched only over `https`, asynchronously, capped at 2 MiB and cached by URL (failures are cached too).
- D-Bus: `GetState` first, `StateChanged` with stale-revision dropping, `NameOwnerChanged`, reconnect with backoff (0.5 s to 30 s), no polling. Progress is interpolated only while playing, and only while the popup is open.
- i18n: en and pt-BR (fluent, `i18n/`).

## Layout

```
applets/cosmic/
  Cargo.toml       own [workspace] + own Cargo.lock: the core `cargo build --locked` never sees libcosmic
  protocol/        crate `ytm-protocol`: pure logic (snapshot parsing, state, backoff, cache). Own workspace, tests run alone
  src/             applet (libcosmic + zbus + reqwest)
  data/            desktop entry and symbolic icons
  i18n/            en, pt-BR
```

## libcosmic pin

The official template (`pop-os/cosmic-applet-template`) does not pin libcosmic: it tracks `master`. This crate pins the `master` commit that was current when it was written: `009fb9d4138f25615122c4ccc42d025472da9cdd` (2026-11-24, libcosmic 1.0.0), with the template's feature set (`applet`, `applet-token`, `dbus-config`, `multi-window`, `tokio`, `wayland`, `winit`). There is no release tag for that line, so no tag is used. Re-evaluate the pin against the libcosmic version shipped in your COSMIC release.

## Build

### Native build prerequisites

For the pinned applet dependency graph and enabled features, the only native library probed at build
time through `pkg-config` is `xkbcommon` (`smithay-client-toolkit` 0.20.0 requires
`xkbcommon.pc`). The `wayland-sys` build uses its `client` + `dlopen` features, so its optional
`wayland-client`, `wayland-cursor`, and `wayland-egl` probes are not enabled. There is no native
`fontconfig` build probe in this graph; the earlier broad `wayland, xkbcommon, fontconfig, ...`
wording did not describe the actual build requirements. The COSMIC session supplies the Wayland
runtime libraries when the applet runs.

Install the `pkg-config` command and the package that provides `xkbcommon.pc`. The installer only
checks these prerequisites; it never installs system packages or runs `sudo`.

| Distribution / verification scope | Package providing `pkg-config` | Package providing `xkbcommon.pc` | Suggested command |
|---|---|---|---|
| Arch Linux (verified on this build host) | `pkgconf` | `libxkbcommon` | `sudo pacman -S --needed pkgconf libxkbcommon` |
| Debian 13 (Trixie, verified) | `pkgconf` | `libxkbcommon-dev` | `sudo apt install pkgconf libxkbcommon-dev` |
| Fedora 45 (verified) | `pkgconf-pkg-config` | `libxkbcommon-devel` | `sudo dnf install pkgconf-pkg-config libxkbcommon-devel` |
| Ubuntu 26.10 (real-session test; installed package names not reported) | not verified | not verified | not verified |
| Other apt / dnf releases | not verified | not verified | Check which packages provide `pkg-config` and `xkbcommon.pc` for that release. |
| zypper distributions | not verified | not verified | Check which packages provide `pkg-config` and `xkbcommon.pc` for that distribution. |

The Arch names were checked with `pacman -Q` and `pkg-config --exists xkbcommon`. Debian package
contents were checked in the official [Debian Trixie `libxkbcommon-dev` file list](https://packages.debian.org/trixie/amd64/libxkbcommon-dev/filelist)
and [`pkgconf` file list](https://packages.debian.org/trixie/amd64/pkgconf/filelist). Fedora package
contents were checked in the official [Fedora 45 `libxkbcommon-devel` record](https://packages.fedoraproject.org/pkgs/libxkbcommon/libxkbcommon-devel/fedora-45.html)
and [`pkgconf-pkg-config` record](https://packages.fedoraproject.org/pkgs/pkgconf/pkgconf-pkg-config/fedora-45.html).

Check the module before building:

```sh
pkg-config --exists xkbcommon
pkg-config --modversion xkbcommon
```

```sh
cd applets/cosmic
(cd protocol && cargo test --locked)   # pure logic, no libcosmic
cargo build --release --locked         # the applet (needs pkg-config and xkbcommon.pc)
# or: just test-protocol / just build-release (requires `just`)
```

## Install (per user)

```sh
install -Dm0755 target/release/ytm-rs-cosmic ~/.local/bin/ytm-rs-cosmic
install -Dm0644 data/io.github.jeansbitencourt.YtmRsApplet.desktop \
  ~/.local/share/applications/io.github.jeansbitencourt.YtmRsApplet.desktop
install -Dm0644 data/icons/io.github.jeansbitencourt.YtmRsApplet-symbolic.svg \
  ~/.local/share/icons/hicolor/scalable/apps/io.github.jeansbitencourt.YtmRsApplet.svg
```

System-wide, use `/usr/bin` and `/usr/share/...` instead (`just prefix=/usr install`).

**Not validated:** that the COSMIC panel discovers a per-user desktop entry in `~/.local/share/applications`. If the applet does not appear under Settings, Desktop, Panel, Applets, a system-wide install is the more likely path. Also, the binary needs `ytm-rs` in the panel's `PATH` for the offline "Open TUI" action, and `~/.local/bin` may not be in that `PATH`.

Add the applet to the panel by hand (Settings, Desktop, Panel). This project does not edit the panel configuration.

## What has and has not been validated

Validated (on a Linux dev machine, not COSMIC):

- `cd protocol && cargo test --locked`: 36 unit tests of the pure logic (snapshot parsing, stale revisions, interpolation only while playing, backoff, cover cache, URL/text validation).
- `cargo build --locked` of the applet against the pinned libcosmic.
- `dbus-run-session -- cargo test --locked dbus::`: the D-Bus watcher against a **mock** daemon on a private bus (offline -> connecting -> `GetState` -> `StateChanged` -> `ToggleLike` -> name released).
- The core `cargo build --locked` does not resolve libcosmic (`Cargo.lock` of the core has no libcosmic).

The owner reported a real-session test on Ubuntu 26.10 with COSMIC 1.12.0: the applet
appeared in the panel applet list and its TUI action worked. The exact package names
installed for the applet build prerequisites were not reported, so they remain
unverified for Ubuntu 26.10.

NOT validated:

- Other panel behavior in a real COSMIC session (popup placement, sizing, tooltip, theme, DPI, panel restart).
- Per-user desktop-entry discovery by the panel (see Install).
- The real YTM-RS daemon (only a mock of the documented contract), real MPRIS controls, seek via `SetPosition`.
- Detailed cover rendering across formats; covers appeared as blocks in the terminals tested
  (owner report; cause not isolated), and webp covers show the placeholder.
- Keyboard navigation and screen-reader labels (labels/tooltips are set, behaviour untested).
- Icon-theme names used in the popup (`media-playback-start-symbolic`, ...) exist in the COSMIC icon theme.
- `justfile` (`just` is not installed on the dev machine; the commands in "Install" are the tested-by-reading equivalent).
