// KAgent Voice: the widget of kagentd (voice waveform, what the agent is doing, alerts).
// The link to the daemon is DaemonClient.qml; this file is the Plasma side.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.components as PlasmaComponents
import org.kde.kirigami as Kirigami

PlasmoidItem {
    id: root

    DaemonClient { id: client }
    readonly property string agentState: client.agentState
    readonly property string token: client.token
    readonly property var samples: client.samples
    readonly property int alertsOpen: client.alertsOpen
    readonly property int watchMinutes: client.watchMinutes
    readonly property string watchGoal: client.watchGoal
    readonly property string detail: client.detail
    function openUi() { client.openUi() }
    function stopAll() { client.stopAll() }
    function demo() { client.demo() }

    readonly property var stateLabels: ({
        offline: i18n("KAgent is not running"),
        idle: i18n("Idle"),
        thinking: i18n("Thinking..."),
        tool: i18n("Running a tool"),
        approval: i18n("Waiting for your approval"),
        speaking: i18n("Speaking"),
        listening: i18n("Listening"),
    })
    readonly property string statusText: {
        const base = stateLabels[agentState] || agentState
        return detail ? base + ": " + detail : base
    }

    toolTipMainText: i18n("KAgent")
    toolTipTextFormat: Text.PlainText
    toolTipSubText: {
        let text = alertsOpen > 0 ? statusText + "\n" + i18np("%1 open alert", "%1 open alerts", alertsOpen) : statusText
        if (watchMinutes > 0)
            text += "\n" + i18n("Watching the screen, %1 min left: %2", watchMinutes, watchGoal)
        return text
    }
    Plasmoid.icon: agentState === "approval" ? "dialog-warning"
        : agentState === "offline" ? "audio-input-microphone-muted" : "audio-input-microphone"
    Plasmoid.status: agentState === "approval" || alertsOpen > 0 ? PlasmaCore.Types.NeedsAttentionStatus
        : agentState === "offline" ? PlasmaCore.Types.PassiveStatus : PlasmaCore.Types.ActiveStatus

    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: i18n("Open KAgent")
            icon.name: "internet-web-browser"
            enabled: root.token !== ""
            onTriggered: root.openUi()
        },
        PlasmaCore.Action {
            text: i18n("Stop everything")
            icon.name: "process-stop"
            enabled: root.token !== ""
            onTriggered: root.stopAll()
        },
        PlasmaCore.Action {
            text: i18n("Test waveform")
            icon.name: "media-playback-start"
            enabled: root.token !== ""
            onTriggered: root.demo()
        }
    ]

    // ---------------------------------------------------------------- views

    // ---------------------------------------------------------------- views

    compactRepresentation: MouseArea {
        Layout.minimumWidth: Kirigami.Units.gridUnit * 4
        Layout.preferredWidth: Kirigami.Units.gridUnit * 6
        Layout.minimumHeight: Kirigami.Units.gridUnit
        hoverEnabled: true
        onClicked: root.expanded = !root.expanded

        Waveform {
            anchors.fill: parent
            anchors.margins: Kirigami.Units.smallSpacing / 2
            samples: root.samples
            agentState: root.agentState
            style: Plasmoid.configuration.style
        }
        // The eye of a running screen watch: the owner is never watched without seeing it.
        Row {
            visible: root.watchMinutes > 0
            anchors.top: parent.top
            anchors.left: parent.left
            spacing: 2
            Kirigami.Icon {
                source: "view-visible"
                width: Math.round(parent.parent.height * 0.5)
                height: width
            }
            PlasmaComponents.Label {
                text: i18n("%1 min", root.watchMinutes)
                font.pixelSize: parent.parent.height * 0.4
                font.bold: true
            }
        }
        Rectangle {
            visible: root.alertsOpen > 0
            anchors.top: parent.top
            anchors.right: parent.right
            width: Math.max(height, badgeText.implicitWidth + 6)
            height: Math.round(parent.height * 0.55)
            radius: height / 2
            color: Kirigami.Theme.negativeTextColor
            PlasmaComponents.Label {
                id: badgeText
                anchors.centerIn: parent
                text: root.alertsOpen > 99 ? "99+" : root.alertsOpen
                color: "white"
                font.pixelSize: parent.height * 0.7
                font.bold: true
            }
        }
    }

    fullRepresentation: ColumnLayout {
        Layout.preferredWidth: Kirigami.Units.gridUnit * 20
        Layout.preferredHeight: Kirigami.Units.gridUnit * 8
        Layout.minimumWidth: Kirigami.Units.gridUnit * 10
        Layout.minimumHeight: Kirigami.Units.gridUnit * 4
        spacing: Kirigami.Units.smallSpacing

        Waveform {
            Layout.fillWidth: true
            Layout.fillHeight: true
            samples: root.samples
            agentState: root.agentState
            style: Plasmoid.configuration.style
        }

        RowLayout {
            Layout.fillWidth: true
            visible: Plasmoid.configuration.showLabel

            Kirigami.Icon {
                source: Plasmoid.icon
                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                Layout.preferredHeight: Kirigami.Units.iconSizes.small
            }
            PlasmaComponents.Label {
                Layout.fillWidth: true
                text: root.statusText
                elide: Text.ElideRight
                color: root.agentState === "approval" ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
            }
            Kirigami.Icon {
                visible: root.watchMinutes > 0
                source: "view-visible"
                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                Layout.preferredHeight: Kirigami.Units.iconSizes.small
            }
            PlasmaComponents.Label {
                visible: root.watchMinutes > 0
                text: i18n("watching, %1 min", root.watchMinutes)
                elide: Text.ElideRight
            }
            PlasmaComponents.Label {
                visible: root.alertsOpen > 0
                text: i18np("%1 alert", "%1 alerts", root.alertsOpen)
                color: Kirigami.Theme.negativeTextColor
            }
            PlasmaComponents.ToolButton {
                icon.name: "internet-web-browser"
                enabled: root.token !== ""
                onClicked: root.openUi()
                PlasmaComponents.ToolTip { text: i18n("Open KAgent") }
            }
            PlasmaComponents.ToolButton {
                icon.name: "process-stop"
                enabled: root.token !== "" && root.agentState !== "idle" && root.agentState !== "offline"
                onClicked: root.stopAll()
                PlasmaComponents.ToolTip { text: i18n("Stop everything") }
            }
        }
    }
}
