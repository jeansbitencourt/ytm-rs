/*
 * YTM-RS Plasma 6 widget (EXPERIMENTAL, not tested on a real Plasma session).
 * SPDX-License-Identifier: MIT
 *
 * State comes from `ytm-rs ctl waybar` (reads status.json, never starts the
 * daemon). Commands run `ytm-rs ctl ...` through the "executable" data engine
 * with fixed argv built in lib.js. See ../../../DESIGN.md.
 */
import QtQuick
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.plasma5support as Plasma5Support

import "lib.js" as Lib

PlasmoidItem {
    id: root

    // ---- state ------------------------------------------------------------
    property var ytm: Lib.offlineState("daemon")
    property string coverUrl: ""
    property double anchorMs: 0
    property real displayPosition: 0
    property bool statusInFlight: false
    property double statusStartedAt: 0

    readonly property string bin: Lib.resolveCommand(Plasmoid.configuration.ytmCommand)
    readonly property bool controlsEnabled: Lib.controlsEnabled(ytm)
    readonly property bool canOpenTui: Lib.canOpenTui(ytm)
    readonly property bool canSeek: seekLoader.item !== null && Lib.canSeek(seekLoader.item.player, ytm)

    // ---- text -------------------------------------------------------------
    function kindLabel(state) {
        switch (state.kind) {
        case "playing": return i18n("Playing")
        case "paused": return i18n("Paused")
        case "buffering": return i18n("Loading track")
        case "error": return i18n("Playback failed")
        case "idle": return state.tuiOpen ? i18n("Window open") : i18n("Idle")
        default: return state.reason === "missing" ? i18n("ytm-rs command not found") : i18n("Not running")
        }
    }

    function tooltipTitle() {
        return (ytm.hasTrack && ytm.title !== "") ? ytm.title : "YTM-RS"
    }

    function tooltipSubtitle() {
        var parts = [kindLabel(ytm)]
        if (ytm.hasTrack && ytm.artist !== "")
            parts.push(ytm.artist)
        if (ytm.kind === "error" && ytm.error !== "")
            parts.push(ytm.error)
        return parts.join(" — ")
    }

    // ---- Plasma integration -------------------------------------------------
    Plasmoid.status: PlasmaCore.Types.ActiveStatus   // permanent icon, even when offline
    Plasmoid.icon: Lib.iconName(ytm.kind)
    toolTipMainText: Lib.plainTooltip(tooltipTitle())
    toolTipSubText: Lib.plainTooltip(tooltipSubtitle())

    compactRepresentation: CompactRepresentation { host: root }
    fullRepresentation: FullRepresentation { host: root }

    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: i18n("Play / Pause")
            icon.name: "media-playback-start"
            enabled: root.controlsEnabled
            onTriggered: root.run("toggle")
        },
        PlasmaCore.Action {
            text: i18n("Next track")
            icon.name: "media-skip-forward"
            enabled: root.controlsEnabled
            onTriggered: root.run("next")
        },
        PlasmaCore.Action {
            text: i18n("Previous track")
            icon.name: "media-skip-backward"
            enabled: root.controlsEnabled
            onTriggered: root.run("prev")
        },
        PlasmaCore.Action {
            text: i18n("Stop")
            icon.name: "media-playback-stop"
            enabled: root.controlsEnabled
            onTriggered: root.run("stop")
        },
        PlasmaCore.Action {
            text: i18n("Open YTM-RS")
            icon.name: "utilities-terminal"
            enabled: root.canOpenTui
            onTriggered: root.run("launch")
        }
    ]

    // ---- commands -------------------------------------------------------------
    // The "executable" engine runs the source string through a shell. The
    // strings here are fixed templates from lib.js; the only variable part is
    // the validated binary path and an integer volume in 0..100.
    Plasma5Support.DataSource {
        id: executor
        engine: "executable"
        connectedSources: []

        onNewData: (sourceName, data) => {
            disconnectSource(sourceName)
            if (sourceName === root.statusCommand()) {
                root.statusInFlight = false
                root.handleStatusResult(data)
            } else {
                // After an action, refresh quickly (or after the TUI had time to start).
                refreshTimer.interval = sourceName === Lib.buildCommand(root.bin, "launch") ? 2000 : 250
                refreshTimer.restart()
            }
        }
    }

    function statusCommand() {
        return Lib.buildCommand(bin, "status")
    }

    function run(action, arg) {
        if (action !== "launch" && !controlsEnabled)
            return
        if (action === "launch" && !canOpenTui)
            return
        var cmd = Lib.buildCommand(bin, action, arg)
        if (cmd !== null)
            executor.connectSource(cmd)
    }

    function togglePlayback() {
        run("toggle")
    }

    function setVolume(percent) {
        run("volume", percent)
    }

    function seekTo(seconds) {
        if (canSeek)
            seekLoader.item.setPosition(Lib.secondsToMicros(seconds))
    }

    // ---- polling --------------------------------------------------------------
    function poll() {
        var cmd = statusCommand()
        if (cmd === null)
            return
        var now = Date.now()
        if (statusInFlight) {
            // A previous poll hung for too long: drop it and retry.
            if (now - statusStartedAt < 8000)
                return
            executor.disconnectSource(cmd)
        }
        statusInFlight = true
        statusStartedAt = now
        executor.connectSource(cmd)
    }

    function applyState(next) {
        var now = Date.now()
        ytm = next
        if (coverUrl !== next.coverUrl)
            coverUrl = next.coverUrl
        anchorMs = Lib.anchorTime(next, now)
        displayPosition = Lib.positionAt(next, anchorMs, now)
    }

    function handleStatusResult(data) {
        var code = data["exit code"]
        if (code === 127) {
            applyState(Lib.offlineState("missing"))
            return
        }
        if (code !== undefined && code !== 0) {
            applyState(Lib.offlineState("invalid"))
            return
        }
        var parsed = Lib.parseWaybar(data["stdout"], Date.now())
        applyState(parsed !== null ? parsed : Lib.offlineState("invalid"))
    }

    Timer {
        id: pollTimer
        interval: Lib.pollInterval(root.ytm.kind, root.expanded)
        repeat: true
        running: true
        onTriggered: root.poll()
    }

    Timer {
        id: refreshTimer
        repeat: false
        onTriggered: root.poll()
    }

    // Local progress interpolation: only while the popup is open and playing.
    Timer {
        interval: 1000
        repeat: true
        running: root.expanded && root.ytm.kind === "playing"
        onTriggered: root.displayPosition = Lib.positionAt(root.ytm, root.anchorMs, Date.now())
    }

    onExpandedChanged: {
        if (expanded)
            poll()
    }

    Component.onCompleted: poll()

    // MPRIS (seek only). Instantiated only while the popup is open and the
    // daemon is up, so it costs nothing when collapsed. A load error simply
    // leaves `item` null and hides the seek bar.
    Loader {
        id: seekLoader
        active: root.expanded && root.ytm.daemonRunning
        source: "MprisSeek.qml"
    }
}
