import QtQuick
import QtQuick.Controls as QQC2

import org.kde.kirigami as Kirigami

Kirigami.FormLayout {
    property bool cfg_showPercentage

    QQC2.CheckBox {
        Kirigami.FormData.label: i18n("Icon:")
        text: i18n("Show battery percentage on icon when not fully charged")
        checked: cfg_showPercentage
        onToggled: cfg_showPercentage = checked
    }
}
