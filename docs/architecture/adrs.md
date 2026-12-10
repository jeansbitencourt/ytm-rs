# Architecture decision records: multi-desktop Linux integration

Base: `main` at `fc4baf3`. Decisions below were taken while implementing the plan in
`plans/ytm-rs-desktop-integration-plan.md`; each one lists what was verified and what was not.

## ADR-1 — MPRIS through zbus, not souvlaki

**Decision.** One `zbus` 5 connection (tokio runtime) serves MPRIS2 *and* the private API; `souvlaki`
was removed.

**Why.** souvlaki 0.7 gave `Play/Pause/Toggle/Next/Previous/Stop` and a metadata/position push, but
the daemon needs `Seek`/`SetPosition`, `Volume` (read/write), `Raise`, `CanSeek`/`CanGoNext` that follow
real state, `Seeked`, and a second interface on the same bus connection. With zbus all of that is a few
hundred lines, and it is testable on a private `dbus-daemon` without a desktop.

**Verified.** `tests/dbus_service.rs` (9 tests on a private bus) and an end-to-end run of the real
daemon under `dbus-run-session`: both names owned, `gdbus` reads/sets, three daemons started at once
leave exactly one. **Not verified:** `playerctl` itself (not installed here) and desktop media widgets.

**Seek audit.** The backend always supported seeking (`MpvCommand::Seek` / `SeekAbsolute`, used by the
IPC `Seek` command and by video/audio switching). MPRIS `CanSeek` is true only with a current track of
known duration; `Seek` past the end acts as `Next`, before the start clamps to 0, `SetPosition` ignores
other track ids and out-of-range values. A new `DaemonCommand::SeekTo(f64)` (absolute seconds) was added
to the IPC protocol; old clients are unaffected (externally tagged enum, additive variant).

## ADR-2 — Private API

**Decision.** `io.github.jeansbitencourt.YtmRs` / `/io/github/jeansbitencourt/YtmRs` /
`…Player1`, schema version 1, documented in `docs/desktop/dbus-api.md` with introspection XML.

**Why.** Applets need a typed snapshot, a like toggle, "open the TUI" and volume. Everything else
(play/pause/…) stays on MPRIS to avoid duplicated surfaces. Optional values are absent keys in `a{sv}`
because D-Bus has no null. `liked` is a string enum (`unknown|unavailable|liked|not_liked`). The revision
is bumped only on effective changes; position drift is interpolated by clients (monotonic clock, only
while playing) so there is no per-second traffic. Errors never carry URLs/tokens: URLs become `[url]`,
long opaque words `[redacted]`, control and bidi characters are stripped, length is capped.

**Compatibility.** `ytm-rs ctl`, the Unix socket and `status.json` are unchanged (one additive change:
`class` and `alt` fields, which Waybar needs for CSS).

## ADR-3 — Lifecycle

* The daemon stays on demand; closing the TUI never stops playback. No service is enabled automatically.
* One daemon per user: `daemon.lock` (`flock`, `O_NOFOLLOW`) is held for the daemon's life. A socket
  is stale only if nobody holds that lock, so a busy daemon's socket is never removed (before this
  change a second daemon unconditionally deleted and re-bound the socket). Concurrent clients are
  serialised through `spawn.lock`, so simultaneous clicks start one daemon.
* D-Bus failure is non-fatal: logged, and the daemon keeps working.
* The bus names are requested with `DoNotQueue`; a second owner cannot steal them.

## ADR-4 — Installation and activation

* `bin/install` (bash) detects distro and *session* separately; the session alone chooses the
  integration. Rules are implemented twice (Rust `src/desktop/detect.rs`, shell `bin/lib/detect.sh`)
  and both are checked against the same fixture table, `tests/fixtures/detection.tsv`.
* Dry-run does not build, write, download or activate. Files are committed atomically with a rollback
  journal; own files that are replaced are backed up. Package builds use `DESTDIR` (no manifest,
  no activation).
* **Activation policy.** Only the Omarchy rescan is automatic by default (it is the validated, official
  and idempotent path). GNOME/KDE/COSMIC are *experimental*: files are registered, enabling needs
  `--activate`, and adding a widget to a panel is always manual. Waybar configs are never edited.
* Manifest: `$XDG_STATE_HOME/ytm-rs/install-manifest.json`, one entry per line, no secrets.

## ADR-5 — Workspace and packaging

* No Cargo workspace for the core. The COSMIC applet is a **separate crate with its own lockfile**
  (`applets/cosmic`, plus `applets/cosmic/protocol`). `cargo tree` of the core contains no libcosmic,
  iced, GTK or Qt (checked in CI).
* The plan's `crates/ytm-protocol` was **not** extracted: the only Rust consumer is the COSMIC applet,
  which keeps its own small protocol crate. Extract when a second consumer exists.
* Arch ships split packages; DEB/RPM are built from a `DESTDIR` staging of the same installer.
* Omarchy is packaged as files under `/usr/share/ytm-rs/omarchy` (its plugin directory is per-user).

## F0 baseline

| Item | Result |
|---|---|
| Base commit | `fc4baf3` |
| `cargo test --all-targets` | 49 unit tests pass; integration: 10 of 11 pass |
| Failing at baseline | `test_oauth_user_profile_and_library_live`: a **live** test that needs the maintainer's real OAuth account and network; it is not part of CI |
| Performance | see `docs/desktop/performance.md` |
