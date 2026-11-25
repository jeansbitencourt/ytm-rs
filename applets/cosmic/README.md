# YTM-RS COSMIC applet (EXPERIMENTAL)

> **Status: experimental. Not tested on a real COSMIC session.** Read "What has and has not been validated" below before relying on any of this.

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

System libraries required by libcosmic (wayland, xkbcommon, fontconfig, ...) must be installed by you; nothing here installs packages.

```sh
cd applets/cosmic
(cd protocol && cargo test --locked)   # pure logic, no libcosmic
cargo build --release --locked         # the applet (needs libcosmic's system libs)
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

NOT validated:

- Running inside a real COSMIC panel (popup placement, sizing, tooltip, theme, DPI, panel restart).
- Per-user desktop-entry discovery by the panel (see Install).
- The real YTM-RS daemon (only a mock of the documented contract), real MPRIS controls, seek via `SetPosition`.
- Cover rendering with real covers (decoding is libcosmic/iced's; webp covers will show the placeholder).
- Keyboard navigation and screen-reader labels (labels/tooltips are set, behaviour untested).
- Icon-theme names used in the popup (`media-playback-start-symbolic`, ...) exist in the COSMIC icon theme.
- `justfile` (`just` is not installed on the dev machine; the commands in "Install" are the tested-by-reading equivalent).
