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
    property var samples: []
    property string style: "bars"
    // A wide slot (a panel on top or a desktop widget) shows the waveform next to the icon.
    readonly property bool wide: width >= Kirigami.Units.gridUnit * 5

    signal toggle()

    Layout.minimumWidth: Kirigami.Units.iconSizes.small
    Layout.minimumHeight: Kirigami.Units.iconSizes.small
    Layout.preferredWidth: Kirigami.Units.gridUnit * 6
    hoverEnabled: true
    onClicked: compact.toggle()

    Waveform {
        visible: compact.wide
        anchors.left: parent.left
        anchors.right: icon.left
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.margins: Kirigami.Units.smallSpacing / 2
        samples: compact.samples
        agentState: compact.agentState
        style: compact.style
    }

    Kirigami.Icon {
        id: icon
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        width: height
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
