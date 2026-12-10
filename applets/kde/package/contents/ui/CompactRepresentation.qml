/* SPDX-License-Identifier: MIT */
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.kirigami as Kirigami

import "lib.js" as Lib

// Panel icon. Primary click toggles the popup (Plasma convention); middle
// click toggles play/pause. Only the icon is shown, so horizontal and
// vertical panels use the same square layout.
Item {
    id: compact

    property var host

    readonly property bool vertical: Plasmoid.formFactor === PlasmaCore.Types.Vertical
    readonly property string kind: host ? host.ytm.kind : "offline"

    Layout.minimumWidth: Kirigami.Units.iconSizes.small
    Layout.minimumHeight: Kirigami.Units.iconSizes.small
    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
    Layout.preferredHeight: Kirigami.Units.iconSizes.medium

    activeFocusOnTab: true
    Accessible.role: Accessible.Button
    Accessible.name: host ? host.toolTipMainText : "YTM-RS"
    Accessible.description: host ? host.toolTipSubText : ""
    Accessible.onPressAction: compact.togglePopup()

    function togglePopup() {
        if (host)
            host.expanded = !host.expanded
    }

    Keys.onPressed: event => {
        if (event.key === Qt.Key_Space || event.key === Qt.Key_Return
                || event.key === Qt.Key_Enter || event.key === Qt.Key_Select) {
            compact.togglePopup()
            event.accepted = true
        }
    }

    Kirigami.Icon {
        anchors.centerIn: parent
        width: Math.min(parent.width, parent.height)
        height: width
        source: Lib.iconName(compact.kind)
        active: mouseArea.containsMouse
        // Dimmed when the daemon is not running; the tooltip says why too.
        opacity: compact.kind === "offline" ? 0.6 : 1
    }

    MouseArea {
        id: mouseArea
        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton | Qt.MiddleButton
        onClicked: mouse => {
            if (mouse.button === Qt.MiddleButton) {
                if (compact.host)
                    compact.host.togglePlayback()
            } else {
                compact.togglePopup()
            }
        }
    }
}
