// The popup: the state, the buttons that go through the daemon's routes, the last refusal, alerts.
// Every text that comes from the daemon (detail, notice, goal) is shown as plain text.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasmoid
import org.kde.kirigami as Kirigami

ColumnLayout {
    id: full

    required property var client
    required property string statusText
    required property color stateColor
    required property bool showLabel
    required property string style
    required property bool expanded      // the popup is open: the orb animates only then

    readonly property bool orbLook: Plasmoid.configuration.popupLook === "orb"

    Layout.preferredWidth: Kirigami.Units.gridUnit * 20
    Layout.preferredHeight: Kirigami.Units.gridUnit * (orbLook ? 18 : 10)
    Layout.minimumWidth: Kirigami.Units.gridUnit * 12
    Layout.minimumHeight: Kirigami.Units.gridUnit * 6
    spacing: Kirigami.Units.smallSpacing

    readonly property bool online: full.client.connected

    RowLayout {
        Layout.fillWidth: true
        visible: full.showLabel
        Rectangle {
            Layout.preferredWidth: Kirigami.Units.gridUnit / 2
            Layout.preferredHeight: Kirigami.Units.gridUnit / 2
            radius: width / 2
            color: full.stateColor
        }
        PlasmaComponents.Label {
            Layout.fillWidth: true
            text: full.statusText
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: full.client.agentState === "approval" ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
        }
        PlasmaComponents.Label {
            visible: full.client.alertsOpen > 0
            text: i18np("%1 alert", "%1 alerts", full.client.alertsOpen)
            color: Kirigami.Theme.negativeTextColor
        }
    }

    // The daemon is not reachable: say so, never a stale state.
    PlasmaComponents.Label {
        Layout.fillWidth: true
        visible: !full.online
        wrapMode: Text.WordWrap
        textFormat: Text.PlainText
        color: Kirigami.Theme.disabledTextColor
        text: full.client.token === ""
            ? i18n("No token found. Start KAgent, or set the token file in the widget settings.")
            : i18n("KAgent does not answer on port %1.", Plasmoid.configuration.port)
    }

    RowLayout {
        Layout.fillWidth: true
        visible: full.client.watchMinutes > 0
        Kirigami.Icon {
            source: "view-visible"
            Layout.preferredWidth: Kirigami.Units.iconSizes.small
            Layout.preferredHeight: Kirigami.Units.iconSizes.small
        }
        PlasmaComponents.Label {
            Layout.fillWidth: true
            text: i18n("Watching the screen, %1 min left: %2", full.client.watchMinutes, full.client.watchGoal)
            textFormat: Text.PlainText
            elide: Text.ElideRight
        }
    }

    Orb {
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.minimumHeight: Kirigami.Units.gridUnit * 6
        Layout.preferredHeight: Kirigami.Units.gridUnit * 10
        visible: full.orbLook
        samples: full.client.samples
        level: full.client.level
        levelWho: full.client.levelWho
        agentState: full.client.agentState
        animate: full.expanded
    }

    Waveform {
        visible: !full.orbLook
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.minimumHeight: Kirigami.Units.gridUnit * 2
        samples: full.client.samples
        agentState: full.client.agentState
        style: full.style
    }

    PlasmaComponents.Label {
        Layout.fillWidth: true
        visible: full.client.notice !== ""
        text: full.client.notice
        textFormat: Text.PlainText
        wrapMode: Text.WordWrap
        color: Kirigami.Theme.negativeTextColor
    }

    RowLayout {
        Layout.fillWidth: true
        PlasmaComponents.Button {
            text: full.client.voiceRunning ? i18n("Stop listening") : i18n("Listen")
            icon.name: full.client.voiceRunning ? "media-playback-stop" : "audio-input-microphone"
            enabled: full.online
            onClicked: full.client.voiceRunning ? full.client.stopListening() : full.client.listen()
        }
        PlasmaComponents.Button {
            text: full.client.voiceMuted ? i18n("Unmute") : i18n("Mute")
            icon.name: full.client.voiceMuted ? "audio-input-microphone" : "audio-input-microphone-muted"
            enabled: full.online && full.client.voiceRunning
            onClicked: full.client.setMuted(!full.client.voiceMuted)
        }
        Item { Layout.fillWidth: true }
        PlasmaComponents.ToolButton {
            icon.name: "internet-web-browser"
            enabled: full.online
            onClicked: full.client.openUi()
            PlasmaComponents.ToolTip { text: i18n("Open KAgent") }
        }
        PlasmaComponents.ToolButton {
            icon.name: "process-stop"
            enabled: full.online && full.client.agentState !== "idle"
            onClicked: full.client.stopAll()
            PlasmaComponents.ToolTip { text: i18n("Stop everything") }
        }
    }
}
