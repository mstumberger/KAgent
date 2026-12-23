// The number of open alerts. The number comes from the daemon as an integer; it is the only thing shown.
import QtQuick
import org.kde.plasma.components as PlasmaComponents
import org.kde.kirigami as Kirigami

Rectangle {
    id: badge
    property int count: 0

    visible: count > 0
    width: Math.max(height, label.implicitWidth + 6)
    radius: height / 2
    color: Kirigami.Theme.negativeTextColor

    PlasmaComponents.Label {
        id: label
        anchors.centerIn: parent
        text: badge.count > 99 ? "99+" : String(badge.count)
        textFormat: Text.PlainText
        color: Kirigami.Theme.backgroundColor
        font.pixelSize: Math.max(8, badge.height * 0.7)
        font.bold: true
    }
}
