import test from "node:test"
import assert from "node:assert/strict"
import { loadLib } from "./load-lib.mjs"

const L = loadLib()
const NOW = 1_800_000_000_000

function status(over = {}) {
    return JSON.stringify({
        text: "x", tooltip: "x", status: "playing", daemon_running: true, running: true,
        tui_open: false, title: "Song", artist: "Artist", album: "Album",
        cover_url: "https://i.ytimg.com/vi/abc/hq.jpg", volume: 60, liked: true,
        position: 30.5, duration: 200, updated_at_ms: NOW - 1000, error: null,
        ...over,
    })
}

test("formatTime", () => {
    assert.equal(L.formatTime(0), "00:00")
    assert.equal(L.formatTime(65.9), "01:05")
    assert.equal(L.formatTime(3599), "59:59")
    assert.equal(L.formatTime(3725), "1:02:05")
    assert.equal(L.formatTime(-5), "00:00")
    assert.equal(L.formatTime("abc"), "00:00")
    assert.equal(L.formatTime(Infinity), "00:00")
    assert.equal(L.formatTime(undefined), "00:00")
})

test("sanitizeText strips controls/bidi and truncates", () => {
    assert.equal(L.sanitizeText("a\r\nb\tc"), "a b c")
    assert.equal(L.sanitizeText("x\u0000y\u001bz‮w"), "xyzw")
    assert.equal(L.sanitizeText(null, 10), "")
    assert.equal(L.sanitizeText("  hi  ", 10), "hi")
    assert.equal(L.sanitizeText("abcdefghij", 5), "abcde…")
    // never cut a surrogate pair in half
    const t = L.sanitizeText("abcd\u{1F3B5}efg", 5)
    assert.equal(t, "abcd…")
    assert.ok(!/[\ud800-\udbff]…$/.test(t))
    // markup is kept as text (rendering is PlainText), not interpreted here
    assert.equal(L.sanitizeText("<b>x</b>", 20), "<b>x</b>")
})

test("plainTooltip neutralizes angle brackets", () => {
    const t = L.plainTooltip("<b>Evil</b> & co")
    assert.ok(!/[<>]/.test(t))
    assert.ok(t.includes("& co"))
})

test("clampVolume", () => {
    assert.equal(L.clampVolume(50.4), 50)
    assert.equal(L.clampVolume(150), 100)
    assert.equal(L.clampVolume(-3), 0)
    assert.equal(L.clampVolume(undefined), -1)
    assert.equal(L.clampVolume(null), -1)
    assert.equal(L.clampVolume("x"), -1)
    assert.equal(L.clampVolume(NaN), -1)
})

test("safeCoverUrl accepts only plain https", () => {
    const ok = "https://i.ytimg.com/vi/abc/hq.jpg?x=1"
    assert.equal(L.safeCoverUrl(ok), ok)
    assert.equal(L.safeCoverUrl("https://lh3.googleusercontent.com:443/a=w60"), "https://lh3.googleusercontent.com:443/a=w60")
    for (const bad of [
        "http://i.ytimg.com/a.jpg", "file:///etc/passwd", "ftp://x/y", "//x/y", "javascript:alert(1)",
        "https://user:pw@evil.com/a", "https://evil.com@good.com/a", "https:///nohost", "https://ho st/a",
        "https://a.com/\u0000", "https://a.com/a b", "https://a.com/\n", "https://exa_mple.com/a",
        "https://a.com/<x>", "data:image/png;base64,AAAA", "", null, undefined, 42,
        "https://a.com/" + "a".repeat(600),
    ]) assert.equal(L.safeCoverUrl(bad), "", String(bad).slice(0, 40))
})

test("isSafeCommand / resolveCommand", () => {
    for (const ok of ["ytm-rs", "/usr/bin/ytm-rs", "~/.cargo/bin/ytm-rs", "./ytm-rs", "/opt/ytm_rs+1/bin/ytm-rs"])
        assert.equal(L.isSafeCommand(ok), true, ok)
    for (const bad of ["", " ", "ytm-rs; rm -rf ~", "ytm-rs && id", "$(id)", "`id`", "a b", "-x", "ytm-rs\n", "a|b", "a'b", 'a"b',
        "a>b", "a*b", "a\\b", "~root/x", "x".repeat(201), null, undefined, 3])
        assert.equal(L.isSafeCommand(bad), false, String(bad))
    assert.equal(L.resolveCommand(""), "ytm-rs")
    assert.equal(L.resolveCommand(undefined), "ytm-rs")
    assert.equal(L.resolveCommand("  /usr/bin/ytm-rs "), "/usr/bin/ytm-rs")
    assert.equal(L.resolveCommand("evil; id"), "ytm-rs")
})

test("buildCommand uses fixed argv", () => {
    assert.equal(L.buildCommand("ytm-rs", "status"), "ytm-rs ctl waybar")
    assert.equal(L.buildCommand("ytm-rs", "toggle"), "ytm-rs ctl toggle")
    assert.equal(L.buildCommand("ytm-rs", "next"), "ytm-rs ctl next")
    assert.equal(L.buildCommand("ytm-rs", "prev"), "ytm-rs ctl prev")
    assert.equal(L.buildCommand("ytm-rs", "stop"), "ytm-rs ctl stop")
    assert.equal(L.buildCommand("ytm-rs", "like"), "ytm-rs ctl like")
    assert.equal(L.buildCommand("ytm-rs", "launch"), "ytm-rs launch")
    assert.equal(L.buildCommand("/usr/bin/ytm-rs", "volume", 42), "/usr/bin/ytm-rs ctl volume 42")
    assert.equal(L.buildCommand("ytm-rs", "volume", 250), "ytm-rs ctl volume 100")
    assert.equal(L.buildCommand("ytm-rs", "volume", "7; id"), null)
    assert.equal(L.buildCommand("ytm-rs", "volume", undefined), null)
    // arg is ignored for fixed actions; unknown / prototype names are rejected
    assert.equal(L.buildCommand("ytm-rs", "toggle", "; id"), "ytm-rs ctl toggle")
    assert.equal(L.buildCommand("ytm-rs", "rm"), null)
    assert.equal(L.buildCommand("ytm-rs", "constructor"), null)
    assert.equal(L.buildCommand("ytm-rs", "__proto__"), null)
    assert.equal(L.buildCommand("bad; id", "toggle"), null)
    // `ctl status` (starts the daemon) is never produced
    for (const a of ["status", "toggle", "next", "prev", "stop", "like", "launch", "volume"])
        assert.ok(!/ctl status/.test(L.buildCommand("ytm-rs", a, 1) || ""))
})

test("parseWaybar: offline variants", () => {
    assert.equal(L.parseWaybar("", NOW), null)
    assert.equal(L.parseWaybar("not json", NOW), null)
    assert.equal(L.parseWaybar("[]", NOW), null)
    assert.equal(L.parseWaybar("null", NOW), null)
    assert.equal(L.parseWaybar("x".repeat(40000), NOW), null)
    assert.equal(L.parseWaybar(undefined, NOW), null)
    // missing status.json fallback printed by `ctl waybar`
    let s = L.parseWaybar(JSON.stringify({ text: "🎵 YTM-RS", running: false, daemon_running: false, status: "stopped", stopped: true }), NOW)
    assert.equal(s.kind, "offline")
    assert.equal(s.daemonRunning, false)
    assert.equal(s.reason, "daemon")
    // stale file (daemon died without clearing it)
    s = L.parseWaybar(status({ updated_at_ms: NOW - 6001 }), NOW)
    assert.equal(s.kind, "offline")
    assert.equal(s.reason, "stale")
    assert.equal(L.parseWaybar(status({ updated_at_ms: NOW - 5999 }), NOW).kind, "playing")
    // offline state carries no metadata
    assert.equal(s.title, "")
    assert.equal(s.coverUrl, "")
    assert.equal(s.tuiOpen, false)
})

test("parseWaybar: playing / paused / buffering / error / idle", () => {
    let s = L.parseWaybar(status(), NOW)
    assert.deepEqual(
        { kind: s.kind, t: s.title, a: s.artist, al: s.album, v: s.volume, l: s.liked, p: s.position, d: s.duration, c: s.coverUrl, has: s.hasTrack },
        { kind: "playing", t: "Song", a: "Artist", al: "Album", v: 60, l: true, p: 30.5, d: 200, c: "https://i.ytimg.com/vi/abc/hq.jpg", has: true })
    assert.equal(s.daemonRunning, true)
    assert.equal(L.parseWaybar(status({ status: "paused" }), NOW).kind, "paused")
    assert.equal(L.parseWaybar(status({ status: "buffering" }), NOW).kind, "buffering")
    // error only when nothing is playing/paused/buffering
    s = L.parseWaybar(status({ status: "stopped", error: "boom <b>", title: "No track playing", artist: "", album: "", cover_url: "" }), NOW)
    assert.equal(s.kind, "error")
    assert.equal(s.error, "boom <b>")
    assert.equal(L.parseWaybar(status({ status: "playing", error: "boom" }), NOW).kind, "playing")
    // idle with the daemon's localized "no track" placeholder -> title dropped, UI uses its own text
    s = L.parseWaybar(status({ status: "stopped", title: "No track playing", artist: "", album: "", cover_url: "", tui_open: true }), NOW)
    assert.equal(s.kind, "idle")
    assert.equal(s.title, "")
    assert.equal(s.hasTrack, false)
    assert.equal(s.tuiOpen, true)
    // legacy flags without `status`
    assert.equal(L.parseWaybar(JSON.stringify({ daemon_running: true, playing: true, title: "t" }), NOW).kind, "playing")
    assert.equal(L.parseWaybar(JSON.stringify({ running: true, paused: true }), NOW).kind, "paused")
    // no updated_at_ms: not considered stale
    assert.equal(L.parseWaybar(JSON.stringify({ daemon_running: true, status: "stopped" }), NOW).kind, "idle")
})

test("parseWaybar: untrusted fields", () => {
    const evil = "A".repeat(500) + "‮\u0007\n"
    const s = L.parseWaybar(status({
        title: evil, artist: evil, album: evil, error: null, volume: 9999, position: "x", duration: -4,
        cover_url: "http://insecure/x.png", liked: "yes", tui_open: "true",
    }), NOW)
    assert.ok(s.title.length <= 121 && !/[‮\u0007\n]/.test(s.title))
    assert.ok(s.artist.length <= 101 && s.album.length <= 101)
    assert.equal(s.volume, 100)
    assert.equal(s.position, 0)
    assert.equal(s.duration, 0)
    assert.equal(s.coverUrl, "")
    assert.equal(s.liked, false)
    assert.equal(s.tuiOpen, false)
    assert.equal(L.parseWaybar(status({ volume: undefined }), NOW).volume, -1)
    assert.ok(L.parseWaybar(status({ error: "e".repeat(999), status: "stopped", artist: "", album: "", cover_url: "" }), NOW).error.length <= 181)
})

test("iconName covers all states", () => {
    const names = ["offline", "idle", "buffering", "playing", "paused", "error"].map(L.iconName)
    assert.equal(new Set(names).size, 6)
    assert.equal(L.iconName("nonsense"), L.iconName("offline"))
})

test("positionAt interpolates only while playing and clamps", () => {
    const st = (kind, position = 100, duration = 200) => ({ kind, position, duration, updatedAtMs: NOW - 500 })
    assert.equal(L.anchorTime(st("playing"), NOW), NOW - 500)
    assert.equal(L.anchorTime({ updatedAtMs: 0 }, NOW), NOW)
    assert.equal(L.anchorTime({ updatedAtMs: NOW + 10 }, NOW), NOW)   // clock in the future: use receipt time
    assert.equal(L.anchorTime({ updatedAtMs: NOW - 7000 }, NOW), NOW) // implausibly old: use receipt time
    assert.equal(L.positionAt(st("playing"), NOW, NOW + 2500), 102.5)
    assert.equal(L.positionAt(st("paused"), NOW, NOW + 2500), 100)
    assert.equal(L.positionAt(st("idle"), NOW, NOW + 2500), 100)
    assert.equal(L.positionAt(st("playing", 199.5), NOW, NOW + 5000), 200)        // clamp to duration
    assert.equal(L.positionAt(st("playing", 10, 0), NOW, NOW + 3000), 13)         // unknown duration: no clamp
    assert.equal(L.positionAt(st("playing"), NOW, NOW - 100), 100)                // time going backwards
    assert.equal(L.positionAt(st("playing"), NOW, NOW + 60000), 106)              // bounded drift between polls
    assert.equal(L.positionAt(null, NOW, NOW), 0)
    assert.equal(L.progressFraction(50, 200), 0.25)
    assert.equal(L.progressFraction(500, 200), 1)
    assert.equal(L.progressFraction(5, 0), 0)
})

test("pollInterval is moderate", () => {
    assert.equal(L.pollInterval("playing", true), 1000)
    assert.equal(L.pollInterval("paused", true), 1000)
    assert.equal(L.pollInterval("playing", false), 5000)
    assert.equal(L.pollInterval("buffering", false), 5000)
    assert.equal(L.pollInterval("paused", false), 10000)
    assert.equal(L.pollInterval("idle", false), 10000)
    for (const expanded of [true, false]) {
        assert.ok(L.pollInterval("offline", expanded) >= 5000)
        for (const k of ["idle", "paused", "playing", "error", "buffering", "offline"])
            assert.ok(L.pollInterval(k, expanded) >= 1000)
    }
})

test("controls policy", () => {
    const off = L.offlineState("daemon")
    const on = L.parseWaybar(status(), NOW)
    assert.equal(L.controlsEnabled(off), false)
    assert.equal(L.controlsEnabled(on), true)
    assert.equal(L.controlsEnabled(null), false)
    assert.equal(L.canOpenTui(off), true)
    assert.equal(L.canOpenTui(on), true)
    assert.equal(L.canOpenTui(L.parseWaybar(status({ tui_open: true }), NOW)), false)
})

test("canSeek requires MPRIS CanSeek, a live daemon and a known duration", () => {
    const on = L.parseWaybar(status(), NOW)
    assert.equal(L.canSeek({ CanSeek: true }, on), true)
    assert.equal(L.canSeek({ CanSeek: false }, on), false)
    assert.equal(L.canSeek({}, on), false)
    assert.equal(L.canSeek(null, on), false)
    assert.equal(L.canSeek({ CanSeek: true }, L.offlineState()), false)
    assert.equal(L.canSeek({ CanSeek: true }, L.parseWaybar(status({ duration: 0 }), NOW)), false)
    assert.equal(L.secondsToMicros(1.5), 1500000)
    assert.equal(L.secondsToMicros(-1), 0)
    assert.equal(L.secondsToMicros("x"), 0)
})
