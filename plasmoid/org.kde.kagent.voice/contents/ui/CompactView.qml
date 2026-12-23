// The panel icon: the microphone in the colour of the state, plus the screen-watch eye and the alert badge.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents
import org.kde.kirigami as Kirigami

MouseArea {
    id: compact

    required property string agentState
    required property color stateColor
    required property string iconName
    required property int alertsOpen
    required property int watchMinutes
    property bool muted: false

    signal toggle()

    Layout.minimumWidth: Kirigami.Units.iconSizes.small
    Layout.minimumHeight: Kirigami.Units.iconSizes.small
    Layout.preferredWidth: Kirigami.Units.gridUnit * 2
    hoverEnabled: true
    onClicked: compact.toggle()

    Kirigami.Icon {
        anchors.fill: parent
        anchors.margins: Kirigami.Units.smallSpacing / 2
        source: compact.muted ? "audio-input-microphone-muted" : compact.iconName
        color: compact.stateColor
        isMask: true
        opacity: compact.agentState === "offline" ? 0.5 : 1
    }

    // The eye of a running screen watch: the owner is never watched without seeing it.
    Kirigami.Icon {
        visible: compact.watchMinutes > 0
        anchors.top: parent.top
        anchors.left: parent.left
        width: Math.round(parent.height * 0.4)
        height: width
        source: "view-visible"
    }

    AlertBadge {
        anchors.top: parent.top
        anchors.right: parent.right
        height: Math.round(parent.height * 0.5)
        count: compact.alertsOpen
    }
}
