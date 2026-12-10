/* SPDX-License-Identifier: MIT */
import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.plasma.components as PlasmaComponents3
import org.kde.kirigami as Kirigami

import "lib.js" as Lib

// Popup: cover/title/artist/album, progress, transport, favorite, volume,
// open TUI and stop. All metadata is untrusted: plain text, elided.
Item {
    id: full

    property var host

    readonly property var s: host ? host.ytm : Lib.offlineState("daemon")
    readonly property bool online: s.daemonRunning === true
    readonly property bool failed: s.kind === "error"
    readonly property real duration: s.duration

    Layout.minimumWidth: Kirigami.Units.gridUnit * 18
    Layout.preferredWidth: Kirigami.Units.gridUnit * 22
    Layout.minimumHeight: Kirigami.Units.gridUnit * 15
    Layout.preferredHeight: Kirigami.Units.gridUnit * 17

    function placeholderTitle() {
        if (s.hasTrack && s.title !== "")
            return s.title
        if (!online)
            return s.reason === "missing" ? i18n("ytm-rs command not found") : i18n("YTM-RS is not running")
        return s.tuiOpen ? i18n("Ready") : i18n("No track playing")
    }

    function placeholderSubtitle() {
        if (s.hasTrack && s.artist !== "")
            return s.artist
        if (!online)
            return s.reason === "missing" ? i18n("Check the command in the widget settings.") : i18n("Open YTM-RS to start playing.")
        return s.tuiOpen ? i18n("Terminal window open") : i18n("YouTube Music in the terminal")
    }

    function statusLine() {
        switch (s.kind) {
        case "playing":
            return i18n("Playing (%1 / %2)", Lib.formatTime(host.displayPosition), Lib.formatTime(s.duration))
        case "paused":
            return i18n("Paused (%1 / %2)", Lib.formatTime(host.displayPosition), Lib.formatTime(s.duration))
        case "buffering":
            return i18n("Loading track")
        case "error":
            return i18n("Playback failed")
        case "idle":
            return s.tuiOpen ? i18n("Window open") : i18n("Idle")
        default:
            return s.reason === "missing" ? i18n("Command not found") : i18n("Not running")
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Kirigami.Units.largeSpacing
        spacing: Kirigami.Units.largeSpacing

        // ---- header: cover + text ------------------------------------------
        RowLayout {
            Layout.fillWidth: true
            spacing: Kirigami.Units.largeSpacing

            Rectangle {
                Layout.preferredWidth: Kirigami.Units.gridUnit * 5
                Layout.preferredHeight: Kirigami.Units.gridUnit * 5
                radius: Kirigami.Units.smallSpacing
                color: Kirigami.Theme.alternateBackgroundColor
                border.width: 1
                border.color: Kirigami.Theme.disabledTextColor
                clip: true

                Image {
                    id: cover
                    anchors.fill: parent
                    // Only https URLs validated by lib.js reach here (empty otherwise).
                    // Loaded asynchronously, decoded at a bounded size, cached by URL.
                    source: full.host ? full.host.coverUrl : ""
                    asynchronous: true
                    cache: true
                    fillMode: Image.PreserveAspectCrop
                    sourceSize.width: 256
                    sourceSize.height: 256
                    smooth: true
                    visible: status === Image.Ready
                    Accessible.ignored: true
                }

                Kirigami.Icon {
                    anchors.centerIn: parent
                    width: Kirigami.Units.iconSizes.large
                    height: width
                    source: Lib.iconName(full.s.kind)
                    visible: !cover.visible
                    Accessible.ignored: true
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                spacing: Kirigami.Units.smallSpacing

                Kirigami.Heading {
                    Layout.fillWidth: true
                    level: 3
                    text: full.placeholderTitle()
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 2
                    wrapMode: Text.Wrap
                }

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: full.placeholderSubtitle()
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 1
                }

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    visible: full.s.hasTrack && full.s.album !== ""
                    text: full.s.album
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    opacity: 0.7
                }

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: full.statusLine()
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    color: full.failed ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
                    font: Kirigami.Theme.smallFont
                }
            }
        }

        PlasmaComponents3.Label {
            Layout.fillWidth: true
            visible: full.failed && full.s.error !== ""
            text: full.s.error
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            elide: Text.ElideRight
            maximumLineCount: 3
            color: Kirigami.Theme.negativeTextColor
        }

        // ---- progress / seek ------------------------------------------------
        RowLayout {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            PlasmaComponents3.Label {
                text: Lib.formatTime(full.host ? full.host.displayPosition : 0)
                textFormat: Text.PlainText
                font: Kirigami.Theme.smallFont
            }

            // Seek slider only when MPRIS announces CanSeek; otherwise a plain bar.
            QQC2.Slider {
                id: seekSlider
                Layout.fillWidth: true
                visible: !!full.host && full.host.canSeek === true
                from: 0
                to: full.duration > 0 ? full.duration : 1
                stepSize: 1
                Accessible.name: i18n("Seek")
                Binding on value {
                    when: !seekSlider.pressed
                    value: full.host ? full.host.displayPosition : 0
                }
                onPressedChanged: {
                    if (!pressed && full.host)
                        full.host.seekTo(value)
                }
            }

            PlasmaComponents3.ProgressBar {
                Layout.fillWidth: true
                visible: !seekSlider.visible
                from: 0
                to: 1
                value: Lib.progressFraction(full.host ? full.host.displayPosition : 0, full.duration)
                Accessible.name: i18n("Progress")
            }

            PlasmaComponents3.Label {
                text: Lib.formatTime(full.duration)
                textFormat: Text.PlainText
                font: Kirigami.Theme.smallFont
            }
        }

        // ---- transport + favorite -------------------------------------------
        RowLayout {
            Layout.alignment: Qt.AlignHCenter
            spacing: Kirigami.Units.smallSpacing

            PlasmaComponents3.ToolButton {
                icon.name: "media-skip-backward"
                display: QQC2.AbstractButton.IconOnly
                enabled: !!full.host && full.host.controlsEnabled
                Accessible.name: i18n("Previous track")
                QQC2.ToolTip.text: Accessible.name
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                onClicked: full.host.run("prev")
            }

            PlasmaComponents3.ToolButton {
                id: playPause
                readonly property bool playing: full.s.kind === "playing"
                icon.name: full.s.kind === "buffering" ? "view-refresh"
                    : playing ? "media-playback-pause" : "media-playback-start"
                display: QQC2.AbstractButton.IconOnly
                enabled: !!full.host && full.host.controlsEnabled
                Accessible.name: full.s.kind === "buffering" ? i18n("Loading")
                    : playing ? i18n("Pause") : i18n("Play")
                QQC2.ToolTip.text: Accessible.name
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                onClicked: full.host.run("toggle")
            }

            PlasmaComponents3.ToolButton {
                icon.name: "media-skip-forward"
                display: QQC2.AbstractButton.IconOnly
                enabled: !!full.host && full.host.controlsEnabled
                Accessible.name: i18n("Next track")
                QQC2.ToolTip.text: Accessible.name
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                onClicked: full.host.run("next")
            }

            PlasmaComponents3.ToolButton {
                icon.name: full.s.liked ? "starred-symbolic" : "non-starred-symbolic"
                display: QQC2.AbstractButton.IconOnly
                enabled: !!full.host && full.host.controlsEnabled && full.s.hasTrack
                Accessible.name: full.s.liked ? i18n("Remove from favorites") : i18n("Add to favorites")
                QQC2.ToolTip.text: Accessible.name
                QQC2.ToolTip.visible: hovered
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                onClicked: full.host.run("like")
            }
        }

        // ---- volume -------------------------------------------------------------
        RowLayout {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            Kirigami.Icon {
                source: "audio-volume-medium"
                Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                Accessible.ignored: true
            }

            QQC2.Slider {
                id: volumeSlider
                Layout.fillWidth: true
                from: 0
                to: 100
                stepSize: 1
                enabled: !!full.host && full.host.controlsEnabled && full.s.volume >= 0
                Accessible.name: i18n("Volume")
                // Follow the daemon, except while the user is dragging or a
                // change is still waiting to be sent.
                Binding on value {
                    when: !volumeSlider.pressed && !volumeDebounce.running
                    value: full.s.volume >= 0 ? full.s.volume : 0
                }
                onMoved: volumeDebounce.restart()
            }

            PlasmaComponents3.Label {
                Layout.preferredWidth: Kirigami.Units.gridUnit * 2.5
                horizontalAlignment: Text.AlignRight
                text: Math.round(volumeSlider.value) + "%"
                textFormat: Text.PlainText
            }

            Timer {
                id: volumeDebounce
                interval: 200
                repeat: false
                onTriggered: full.host.setVolume(volumeSlider.value)
            }
        }

        Item { Layout.fillHeight: true }

        // ---- window actions -----------------------------------------------------
        RowLayout {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            PlasmaComponents3.Button {
                Layout.fillWidth: true
                icon.name: "utilities-terminal"
                text: full.s.tuiOpen ? i18n("Window open") : i18n("Open YTM-RS")
                enabled: !!full.host && full.host.canOpenTui
                onClicked: full.host.run("launch")
            }

            PlasmaComponents3.Button {
                Layout.fillWidth: true
                icon.name: "media-playback-stop"
                text: i18n("Stop")
                enabled: !!full.host && full.host.controlsEnabled
                onClicked: full.host.run("stop")
            }
        }
    }
}
