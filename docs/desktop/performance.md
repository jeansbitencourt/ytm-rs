# Performance baseline (F0) and comparison

Method: release builds of `main` (`fc4baf3`) and of this branch, started with `ytm-rs daemon` in an
isolated `HOME`/`XDG_*` under `dbus-run-session` (so the D-Bus service connects to a private bus),
idle, nothing loaded. PSS from `/proc/<pid>/smaps_rollup` of the daemon and its `mpv`; CPU ticks and
voluntary context switches (wake-ups) over 30 s after 6 s of settling. Machine: the maintainer's
Omarchy 4.5 laptop, 2 rounds each.

| Build | daemon PSS | mpv PSS | daemon + mpv | CPU ticks / 30 s (daemon, mpv) | wake-ups/s |
|---|---|---|---|---|---|
| `main` | 7.8 MiB | 39.4 MiB | 46.7 MiB | 0, 1 | 0, 0 |
| branch, session bus | 8.8 MiB | 39.4 MiB | 48.1 MiB | 0, 0–2 | 0, 0 |
| branch, **no** session bus | 7.9 MiB | 39.0 MiB | 47.0 MiB | 0, 0 | 0, 0 |

Reading: the daemon alone is **~15 % larger** with a live D-Bus connection (+1.2 MiB, above the plan's
10 % investigation threshold); the whole process set (daemon + mpv) grows by **~3 %**. Without a bus the
daemon is within ~4 % of `main`, so roughly 0.9 MiB is the cost of the zbus connection itself
(executor, message buffers, two exported interfaces). Idle CPU and wake-ups are unchanged: progress is
never pushed per second and the service wakes only when the daemon state changes.

Not measured (and therefore not claimed):

* **Playing state.** It needs a real YouTube stream; no live traffic is used in tests or CI.
* **Applets.** PSS/CPU with a GNOME/KDE/COSMIC applet loaded needs those desktops.
* IPC latency of `ytm-rs ctl` was not re-measured; the command path through the Unix socket is unchanged.

Numbers are a single machine and two rounds; treat differences under ~0.5 MiB as noise.
