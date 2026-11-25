/* SPDX-License-Identifier: MIT */
import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.kcmutils as KCM

import "lib.js" as Lib

KCM.SimpleKCM {
    id: page

    // Bound to contents/config/main.xml by the Plasma configuration dialog.
    property alias cfg_ytmCommand: commandField.text

    Kirigami.FormLayout {
        QQC2.TextField {
            id: commandField
            Kirigami.FormData.label: i18n("ytm-rs command:")
            placeholderText: Lib.DEFAULT_COMMAND
            Accessible.name: i18n("ytm-rs command")
        }

        QQC2.Label {
            Layout.maximumWidth: Kirigami.Units.gridUnit * 20
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: i18n("Name or absolute path of the executable (no spaces; letters, digits and _ . / + - only; a leading ~/ is allowed). Needed when plasmashell does not have ytm-rs in its PATH. Invalid values fall back to ytm-rs.")
        }
    }
}
