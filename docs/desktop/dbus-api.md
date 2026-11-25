# YTM-RS D-Bus API (interface version 1)

The daemon exposes two things on the **session bus**, both from a single connection:

1. **MPRIS2** — `org.mpris.MediaPlayer2.ytmrs`, object `/org/mpris/MediaPlayer2`.
   Standard player controls (play/pause/next/previous/stop/seek/volume).
2. **YTM-RS private API** — service `io.github.jeansbitencourt.YtmRs`, object
   `/io/github/jeansbitencourt/YtmRs`, interface
   `io.github.jeansbitencourt.YtmRs.Player1` (introspection XML:
   `io.github.jeansbitencourt.YtmRs.Player1.xml`).

The daemon is started on demand. When it is not running, **neither name is on the bus**:
clients show an *offline* state and must watch `NameOwnerChanged` to resync.
If the session bus is unavailable the daemon logs a warning and keeps working
(Unix socket, TUI, `ytm-rs ctl`, `status.json`).

Applets never decode audio, hold cookies or talk to YouTube. Everything goes through the daemon.

## Which interface for what

| Need | Use |
|---|---|
| Play / Pause / PlayPause / Next / Previous / Stop | MPRIS `org.mpris.MediaPlayer2.Player` |
| Seek (relative) / SetPosition (absolute) | MPRIS (`Seek(x µs)`, `SetPosition(o, x µs)`) — only when `CanSeek` is true |
| State snapshot, like, open TUI, volume | Private API |
| Metadata for a *native* media widget | MPRIS `Metadata` |

## Private API

### Snapshot (`a{sv}`)

Optional values have **no null on D-Bus**: an optional key is simply absent from the dictionary.

| Key | D-Bus type | Meaning |
|---|---|---|
| `schema_version` | `u` | Always `1` for this document. Additive changes keep the number; breaking changes bump it. |
| `revision` | `t` | Monotonic per daemon process. Starts at 1. Bumped on every effective change, **not** for position drift. |
| `status` | `s` | `stopped`, `buffering`, `playing`, `paused`. (`offline` is never sent: clients infer it when the name vanishes.) |
| `track_id` | `s` | YouTube video id. Absent without a track. |
| `title`, `artist`, `album` | `s` | Absent without a track; `album` also absent when empty. Untrusted text — render as plain text, never markup. |
| `cover_url` | `s` | `https://` URL only; absent otherwise. |
| `position_ms` | `x` | Position at the instant of the snapshot. |
| `duration_ms` | `x` | Absent when unknown. |
| `volume_percent` | `u` | `0..=100`. |
| `liked` | `s` | `unknown`, `unavailable` (no track or no library login), `liked`, `not_liked`. |
| `tui_open` | `b` | A TUI client is connected. Says nothing about window focus. |
| `capabilities` | `as` | Subset of `play_pause`, `next`, `previous`, `stop`, `seek`, `volume`, `like`, `open_tui`. |
| `error_code` | `s` | Absent without error: `playback_error`, `video_error`. |
| `error_message` | `s` | Sanitised: control chars removed, URLs replaced by `[url]`, at most 200 chars. Never contains tokens/cookies/headers. |

### Methods

| Method | Behaviour | Errors |
|---|---|---|
| `GetState() → a{sv}` | Current snapshot. | — |
| `ToggleLike()` | Queues like/unlike of the current track. Result is observable through `liked` / `error_message`. | `…YtmRs.Error.Unavailable` (no track / not logged in), `…YtmRs.Error.QueueFull` |
| `OpenTui()` | Launches the TUI through the desktop layer. Does not promise focus. | `…YtmRs.Error.Failed` |
| `SetVolume(u percent)` | `0..=100`. | `org.freedesktop.DBus.Error.InvalidArgs` for `> 100`; `…Error.QueueFull` |

Commands are serialised through the daemon's bounded command channel. When it is full the call fails with
`QueueFull` instead of silently dropping the command.

### Properties

`SchemaVersion u`, `Revision t`, `PlaybackStatus s`, `CurrentTrack a{sv}` (keys `track_id`, `title`,
`artist`, `album`, `cover_url`, `duration_ms`; empty dict when no track), `Liked s`, `Volume u`,
`TuiOpen b`, `ErrorMessage s`. All read-only, all emit `org.freedesktop.DBus.Properties.PropertiesChanged`.

### Signal

`StateChanged(t revision, a{sv} snapshot)` — after every effective change.

## Client algorithm (all applets)

1. Watch the bus name `io.github.jeansbitencourt.YtmRs` (`NameOwnerChanged`). No owner ⇒ **offline** UI, with an action to open the TUI
   (`ytm-rs launch`, which does **not** start playback).
2. On owner appearance: call `GetState()`, remember `revision`.
3. On `StateChanged`: drop it if `revision` is lower than or equal to the one you have.
4. Reconnect with exponential backoff (e.g. 0.5 s → 30 s). Never poll at high frequency.
5. Interpolate progress locally with a **monotonic** clock **only while** `status == "playing"`:
   `position = position_ms + (now - received_at)`, clamped to `duration_ms`.
   Re-anchor on every snapshot. No wake-ups while paused/stopped/offline.
6. Fetch cover art asynchronously, only for `https://` URLs, cache by URL, cap size (e.g. 2 MiB), and do not refetch for each update.
7. Treat every string as untrusted: truncate for display, never interpret as markup, never put it in a shell command line.

## MPRIS2 notes

* Identity `YTM-RS`, `DesktopEntry` = `ytm-rs`, `CanRaise` = true (`Raise()` calls the launcher), `CanQuit` = false, `HasTrackList` = false.
* `TrackId` is `/io/github/jeansbitencourt/YtmRs/track/<id>`, where every byte of the video id that is not `[A-Za-z0-9]`
  is encoded as `_xx` (lowercase hex; `_` itself is `_5f`). With no track: `/org/mpris/MediaPlayer2/TrackList/NoTrack`.
* Positions and `Seek` offsets are **microseconds**. Volume is `0.0..=1.0`, mapped to the daemon's `0..=100`.
* `Buffering` is private state: MPRIS reports `Stopped` until MPV confirms playback (no false "Playing").
* `Position` is read on demand (interpolated); `PropertiesChanged` is not emitted for it. `Seeked` is emitted on explicit
  seeks and position jumps.
* Capabilities only announce what works: `CanSeek` needs a track with a known duration; `CanGoNext`/`CanGoPrevious` follow the queue.
* The name is requested without queueing; a second daemon cannot steal it.
