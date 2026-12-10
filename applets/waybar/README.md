# YTM-RS for Waybar (Hyprland, Sway and other compositors)

Works with any compositor that runs [Waybar](https://github.com/Alexays/Waybar). It uses the
legacy JSON contract (`ytm-rs ctl waybar`), so it needs no D-Bus and never starts the daemon.

## Install

```sh
./bin/install --desktop waybar        # core + snippets under ~/.config/ytm-rs/waybar/
```

Then merge `ytm-rs.module.jsonc` into your Waybar config and reload Waybar
(`pkill -SIGUSR2 waybar`). The installer does **not** edit your Waybar config or CSS: they may be
JSONC with comments, and a blind merge could destroy them.

## Behaviour

| Action | Command |
|---|---|
| Left click | `ytm-rs launch` — focus the TUI (Hyprland) or open it; never starts playback |
| Middle click | `ytm-rs ctl toggle` |
| Right click | `ytm-rs ctl next` |
| Scroll | `ytm-rs ctl vol-up` / `vol-down` |

Differences from the Omarchy widget: Waybar custom modules have no rich popup. The tooltip shows the
track; use the TUI for anything else.

CSS classes: `playing`, `paused`, `buffering`, `stopped`, `error`.

Known limitation: tooltips are rendered as Pango markup by Waybar; the module option `escape` only
covers the label. A track title containing markup may render oddly in the tooltip.

Polling is a 2 s `interval` of a short-lived process that only reads a file. A streaming
`ctl watch` mode is planned.
