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

    DaemonClient { id: daemon }
    readonly property string agentState: daemon.agentState
    readonly property string token: daemon.token
    readonly property var samples: daemon.samples
    readonly property int alertsOpen: daemon.alertsOpen
    readonly property int watchMinutes: daemon.watchMinutes
    readonly property string watchGoal: daemon.watchGoal
    readonly property string detail: daemon.detail
    function openUi() { daemon.openUi() }
    function stopAll() { daemon.stopAll() }
    function demo() { daemon.demo() }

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

    readonly property color stateColor: {
        switch (agentState) {
        case "listening": return Kirigami.Theme.positiveTextColor
        case "speaking": case "thinking": case "tool": return Kirigami.Theme.highlightColor
        case "approval": return Kirigami.Theme.negativeTextColor
        case "idle": return Kirigami.Theme.textColor
        default: return Kirigami.Theme.disabledTextColor
        }
    }

    compactRepresentation: CompactView {
        agentState: root.agentState
        stateColor: root.stateColor
        iconName: Plasmoid.icon
        alertsOpen: root.alertsOpen
        watchMinutes: root.watchMinutes
        samples: root.samples
        style: Plasmoid.configuration.style
        muted: daemon.voiceRunning && daemon.voiceMuted
        onToggle: root.expanded = !root.expanded
    }

    fullRepresentation: FullView {
        client: daemon
        statusText: root.statusText
        stateColor: root.stateColor
        showLabel: Plasmoid.configuration.showLabel
        style: Plasmoid.configuration.style
    }
}
