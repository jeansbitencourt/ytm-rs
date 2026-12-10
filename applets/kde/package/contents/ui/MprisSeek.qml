/* SPDX-License-Identifier: MIT */
import QtQuick
import org.kde.plasma.plasma5support as Plasma5Support

// Optional MPRIS access, used only for seeking. Loaded by main.qml while the
// popup is open. If the "mpris2" engine does not exist in the running Plasma
// version, `player` stays empty and the widget simply shows no seek bar.
//
// The source name of a player in the engine is its bus name without the
// "org.mpris.MediaPlayer2." prefix: "ytmrs" for org.mpris.MediaPlayer2.ytmrs.
Item {
    id: seek

    readonly property string playerSource: "ytmrs"
    // Engine data for the player (keys such as CanSeek), or null.
    readonly property var player: mpris.data[seek.playerSource] ? mpris.data[seek.playerSource] : null

    function setPosition(microseconds) {
        var service = mpris.serviceForSource(seek.playerSource)
        if (!service)
            return
        var operation = service.operationDescription("SetPosition")
        operation.microseconds = microseconds
        service.startOperationCall(operation)
    }

    Plasma5Support.DataSource {
        id: mpris
        engine: "mpris2"
        connectedSources: [seek.playerSource]
    }
}
