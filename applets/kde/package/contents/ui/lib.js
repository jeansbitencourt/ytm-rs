.pragma library

// Pure presentation logic for the YTM-RS Plasma widget.
//
// Rules for this file (so it stays loadable both by QML and by node tests):
//  * no QML imports, no Qt globals, no i18n() (it is not visible in a library script);
//  * only plain ES2015 features, no optional chaining / nullish coalescing;
//  * the single export surface is the object assigned at the bottom.
//
// Every string coming from the daemon (title, artist, album, error, cover URL)
// is untrusted text. Nothing here ever builds a shell command from it.

var MAX_RAW_JSON = 32768
var MAX_TITLE = 120
var MAX_ARTIST = 100
var MAX_ALBUM = 100
var MAX_ERROR = 180
var MAX_COVER_URL = 500
var STALE_AFTER_MS = 6000
var DEFAULT_COMMAND = "ytm-rs"

// ---- text ---------------------------------------------------------------

// Remove control characters and bidi/line-separator tricks, collapse
// whitespace controls to a single space and truncate (code-point safe).
function sanitizeText(value, maxLen) {
    var text = (value === undefined || value === null) ? "" : String(value)
    text = text.replace(/[\r\n\t\u2028\u2029]+/g, " ")
    text = text.replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, "")
    text = text.replace(/^\s+|\s+$/g, "")
    if (maxLen > 0 && text.length > maxLen) {
        text = text.slice(0, maxLen)
        var last = text.charCodeAt(text.length - 1)
        if (last >= 0xd800 && last <= 0xdbff)
            text = text.slice(0, -1)
        text = text + "\u2026"
    }
    return text
}

// Tooltips may be interpreted as rich text depending on the Plasma version.
// Neutralise angle brackets so untrusted metadata can never become markup.
function plainTooltip(value) {
    return String(value === undefined || value === null ? "" : value)
        .replace(/</g, "\u2039").replace(/>/g, "\u203a")
}

function formatTime(secs) {
    var total = Number(secs)
    if (!isFinite(total) || total < 0)
        total = 0
    total = Math.floor(total)
    var h = Math.floor(total / 3600)
    var m = Math.floor((total % 3600) / 60)
    var s = total % 60
    var mm = (m < 10 ? "0" : "") + m
    var ss = (s < 10 ? "0" : "") + s
    return h > 0 ? h + ":" + mm + ":" + ss : mm + ":" + ss
}

function clampVolume(value) {
    var n = Number(value)
    if (value === null || value === undefined || value === "" || !isFinite(n))
        return -1
    return Math.max(0, Math.min(100, Math.round(n)))
}

// ---- URLs / commands ------------------------------------------------------

// Only https:// URLs without credentials, whitespace or control characters.
// Returns the URL or "" when it must not be loaded.
function safeCoverUrl(url) {
    if (typeof url !== "string" || url.length === 0 || url.length > MAX_COVER_URL)
        return ""
    if (/[\u0000- \u007f-\u009f\\<>"'`{}|^]/.test(url))
        return ""
    var m = /^https:\/\/([^\/?#]+)(?:[\/?#]|$)/.exec(url)
    if (!m)
        return ""
    var authority = m[1]
    if (authority.indexOf("@") !== -1)
        return ""
    if (!/^[A-Za-z0-9.-]+(?::[0-9]{1,5})?$/.test(authority))
        return ""
    return url
}

// The ytm-rs binary name/path is the only configurable part of a command line.
// The Plasma "executable" engine hands the string to a shell, so it is
// restricted to a conservative character set (no spaces, quotes, $, ;, ...).
function isSafeCommand(cmd) {
    if (typeof cmd !== "string" || cmd.length === 0 || cmd.length > 200)
        return false
    if (cmd.charAt(0) === "-")
        return false
    return /^(~\/)?[A-Za-z0-9_.\/+-]+$/.test(cmd)
}

function resolveCommand(configured) {
    var value = typeof configured === "string" ? configured.replace(/^\s+|\s+$/g, "") : ""
    if (value === "")
        return DEFAULT_COMMAND
    return isSafeCommand(value) ? value : DEFAULT_COMMAND
}

// Fixed argv tables. Only the volume level is variable and it is forced to an
// integer in 0..100 here.
var ACTIONS = {
    status: ["ctl", "waybar"],     // legacy JSON: reads status.json, never starts the daemon
    toggle: ["ctl", "toggle"],
    next: ["ctl", "next"],
    prev: ["ctl", "prev"],
    stop: ["ctl", "stop"],
    like: ["ctl", "like"],
    launch: ["launch"]              // opens the TUI without starting playback
}

// Returns the command line string or null. `bin` must already be safe.
function buildCommand(bin, action, arg) {
    if (!isSafeCommand(bin))
        return null
    if (action === "volume") {
        var level = clampVolume(arg)
        if (level < 0)
            return null
        return bin + " ctl volume " + level
    }
    if (!Object.prototype.hasOwnProperty.call(ACTIONS, action))
        return null
    return bin + " " + ACTIONS[action].join(" ")
}

// ---- state mapping ----------------------------------------------------------

function offlineState(reason) {
    return {
        kind: "offline",
        reason: reason || "daemon",   // daemon | missing | invalid | stale
        daemonRunning: false,
        tuiOpen: false,
        hasTrack: false,
        title: "",
        artist: "",
        album: "",
        coverUrl: "",
        volume: -1,
        liked: false,
        position: 0,
        duration: 0,
        error: "",
        updatedAtMs: 0
    }
}

function numberOrZero(v) {
    var n = Number(v)
    return isFinite(n) && n > 0 ? n : 0
}

// Map the JSON printed by `ytm-rs ctl waybar` to the UI state.
// Returns null when `raw` cannot be parsed (caller decides what to show).
function parseWaybar(raw, nowMs) {
    if (typeof raw !== "string" || raw.length === 0 || raw.length > MAX_RAW_JSON)
        return null
    var data
    try {
        data = JSON.parse(raw)
    } catch (e) {
        return null
    }
    if (data === null || typeof data !== "object" || Array.isArray(data))
        return null

    var updated = numberOrZero(data.updated_at_ms)
    var running = data.daemon_running === true || data.running === true
    if (!running)
        return offlineState("daemon")
    if (updated > 0 && isFinite(nowMs) && nowMs - updated > STALE_AFTER_MS)
        return offlineState("stale")

    var status = typeof data.status === "string" ? data.status : ""
    var playing = status === "playing" || (status === "" && data.playing === true)
    var paused = status === "paused" || (status === "" && data.paused === true)
    var buffering = status === "buffering" || (status === "" && data.buffering === true)
    var error = sanitizeText(data.error, MAX_ERROR)

    var artist = sanitizeText(data.artist, MAX_ARTIST)
    var album = sanitizeText(data.album, MAX_ALBUM)
    var coverUrl = safeCoverUrl(typeof data.cover_url === "string" ? data.cover_url : "")
    // The daemon writes a localized "no track" placeholder into `title` when
    // stopped. Treat it as text of unknown meaning and let the UI show its own.
    var hasTrack = playing || paused || buffering || artist !== "" || album !== "" || coverUrl !== ""

    var kind = playing ? "playing"
        : paused ? "paused"
        : buffering ? "buffering"
        : error !== "" ? "error"
        : "idle"

    return {
        kind: kind,
        reason: "",
        daemonRunning: true,
        tuiOpen: data.tui_open === true,
        hasTrack: hasTrack,
        title: hasTrack ? sanitizeText(data.title, MAX_TITLE) : "",
        artist: hasTrack ? artist : "",
        album: hasTrack ? album : "",
        coverUrl: hasTrack ? coverUrl : "",
        volume: clampVolume(data.volume),
        liked: data.liked === true,
        position: numberOrZero(data.position),
        duration: numberOrZero(data.duration),
        error: error,
        updatedAtMs: updated
    }
}

// Breeze icon names. Offline is distinguished from idle by icon *and* text.
function iconName(kind) {
    switch (kind) {
    case "playing": return "media-playback-start"
    case "paused": return "media-playback-pause"
    case "buffering": return "view-refresh"
    case "error": return "dialog-error"
    case "idle": return "media-playback-stopped"
    default: return "multimedia-player"
    }
}

// Anchor for local interpolation: the instant the daemon wrote the position,
// when that is plausible on this machine; otherwise the instant we received it.
function anchorTime(state, nowMs) {
    var u = state ? state.updatedAtMs : 0
    if (u > 0 && nowMs >= u && nowMs - u <= STALE_AFTER_MS)
        return u
    return nowMs
}

// Position in seconds at `nowMs`. Advances only while playing, never past the
// duration, never more than STALE_AFTER_MS beyond the anchor.
function positionAt(state, anchorMs, nowMs) {
    if (!state)
        return 0
    var pos = state.position
    if (state.kind === "playing") {
        var elapsed = nowMs - anchorMs
        if (elapsed > 0)
            pos += Math.min(elapsed, STALE_AFTER_MS) / 1000
    }
    if (state.duration > 0 && pos > state.duration)
        pos = state.duration
    return pos < 0 ? 0 : pos
}

function progressFraction(position, duration) {
    if (!(duration > 0))
        return 0
    return Math.max(0, Math.min(1, position / duration))
}

// ---- policy ---------------------------------------------------------------------

// Polling period in ms. Each poll spawns `ytm-rs ctl waybar`, so keep it low:
// 1 s only while the popup is open, 5 s collapsed while audio is active,
// 10 s otherwise. Offline is never polled faster than 5 s.
function pollInterval(kind, expanded) {
    if (kind === "offline")
        return expanded ? 5000 : 10000
    if (expanded)
        return 1000
    return (kind === "playing" || kind === "buffering") ? 5000 : 10000
}

// Controls that make the daemon do something. They are disabled while offline
// so that a click can never start the daemon by accident.
function controlsEnabled(state) {
    return !!state && state.daemonRunning === true
}

// `ytm-rs launch` only focuses windows on Hyprland; elsewhere it spawns a new
// terminal. Do not offer it while the daemon reports a TUI client.
function canOpenTui(state) {
    return !state || state.tuiOpen !== true
}

// Seek is offered only when the MPRIS player announces CanSeek (the daemon
// sets it only for a track with a known duration).
function canSeek(mprisPlayerData, state) {
    return !!mprisPlayerData && mprisPlayerData.CanSeek === true
        && !!state && state.daemonRunning === true && state.duration > 0
}

function secondsToMicros(secs) {
    var n = Number(secs)
    if (!isFinite(n) || n < 0)
        n = 0
    return Math.round(n * 1000000)
}

var api = {
    DEFAULT_COMMAND: DEFAULT_COMMAND,
    STALE_AFTER_MS: STALE_AFTER_MS,
    sanitizeText: sanitizeText,
    plainTooltip: plainTooltip,
    formatTime: formatTime,
    clampVolume: clampVolume,
    safeCoverUrl: safeCoverUrl,
    isSafeCommand: isSafeCommand,
    resolveCommand: resolveCommand,
    buildCommand: buildCommand,
    offlineState: offlineState,
    parseWaybar: parseWaybar,
    iconName: iconName,
    anchorTime: anchorTime,
    positionAt: positionAt,
    progressFraction: progressFraction,
    pollInterval: pollInterval,
    controlsEnabled: controlsEnabled,
    canOpenTui: canOpenTui,
    canSeek: canSeek,
    secondsToMicros: secondsToMicros
}

if (typeof module !== "undefined" && module.exports)
    module.exports = api
