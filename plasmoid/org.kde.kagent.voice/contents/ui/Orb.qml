// The voice orb: a glass sphere whose size follows the loudness, a ring of the last moments of voice around it and the waveform inside.
// A port of the web look `orb` (web/src/voice/Orb.tsx) on a Canvas; the rules are in orb.js (tested with node). No shader, no new dependency.
// [U] Context2D createRadialGradient and clip are not confirmed in QML: the sphere is drawn with concentric arc fills of falling alpha and
// the inner line is kept inside by its amplitude (docs/PLASMA-NATIVE.md "Stage 1b"). Only calls Waveform.qml already uses, plus arc/fill/stroke.
import QtQuick
import org.kde.kirigami as Kirigami
import "orb.js" as OrbJs

Canvas {
    id: orb

    // Newest sample last: [{v: 0..1, who}]
    property var samples: []
    property real level: 0                   // 0..1, smoothed by the client
    property string levelWho: ""             // user | assistant | ""
    property string agentState: "offline"    // speaking|listening|thinking|tool|approval|idle|offline
    property bool animate: false             // the popup is shown: only then the breathing timer runs
    property real clock: 0                   // seconds, advanced by the timer

    // The colours in one place (docs/specs/brand.md: Signal, Cyan, approval amber).
    readonly property color assistantColor: "#00FF9F"
    readonly property color userColor: "#00E0FF"
    readonly property color approvalColor: "#FFB547"
    readonly property color offlineColor: Kirigami.Theme.disabledTextColor
    readonly property color idleColor: Qt.alpha(Kirigami.Theme.textColor, 0.6)
    readonly property bool reduceMotion: Kirigami.Units.longDuration === 0   // [U] how Plasma reports reduced motion
    readonly property bool sweeping: agentState === "thinking" || agentState === "tool"
    readonly property int ringCount: 48

    function colorOf(key) {
        return key === "approval" ? approvalColor : key === "offline" ? offlineColor
            : key === "user" ? userColor : key === "assistant" ? assistantColor : idleColor
    }

    Timer {
        interval: 100
        running: orb.animate && orb.visible && orb.agentState !== "offline"
        repeat: true
        onTriggered: { orb.clock += 0.1; orb.requestPaint() }
    }
    onSamplesChanged: if (visible) requestPaint()
    onLevelChanged: if (visible) requestPaint()
    onAgentStateChanged: if (visible) requestPaint()
    onLevelWhoChanged: if (visible) requestPaint()
    onWidthChanged: requestPaint()
    onHeightChanged: requestPaint()

    function circle(ctx, cx, cy, r) {
        ctx.beginPath()
        ctx.arc(cx, cy, r, 0, 2 * Math.PI, false)
    }

    onPaint: {
        const ctx = getContext("2d")
        ctx.reset()
        const size = Math.min(width, height)
        if (size <= 0)
            return
        const cx = width / 2, cy = height / 2
        const c = colorOf(OrbJs.colorKey(agentState, levelWho))
        const r = OrbJs.radius(size, level, OrbJs.breath(clock, agentState, reduceMotion))
        const offline = agentState === "offline"

        // Halo: soft rings of falling alpha around the sphere.
        for (let k = 0; k < 6; k++) {
            circle(ctx, cx, cy, r * (1.7 - k * 0.1))
            ctx.fillStyle = Qt.alpha(c, (offline ? 0.01 : 0.015 + 0.02 * level) )
            ctx.fill()
        }

        // The ring: the last 48 envelope values, the newest at the top, going clockwise.
        const n = ringCount
        const vals = OrbJs.ringValues(samples, n)
        const base = r + size * 0.04
        const room = size / 2 - base - 1
        const sweepAt = sweeping ? Math.floor(((clock * 0.5) % 1) * n) : -1
        ctx.lineWidth = Math.max(1, size / 90)
        ctx.lineCap = "round"
        for (let i = 0; i < n; i++) {
            const a = -Math.PI / 2 + ((i - (n - 1)) / n) * 2 * Math.PI
            const len = Math.max(1, Math.min(room, size * 0.025 + vals[i] * size * 0.12))
            const lit = sweepAt >= 0 && Math.abs(i - sweepAt) <= 2
            ctx.strokeStyle = Qt.alpha(c, offline ? 0.2 : lit ? 0.95 : 0.25 + 0.7 * vals[i])
            ctx.beginPath()
            ctx.moveTo(cx + Math.cos(a) * base, cy + Math.sin(a) * base)
            ctx.lineTo(cx + Math.cos(a) * (base + len), cy + Math.sin(a) * (base + len))
            ctx.stroke()
        }

        // The glass sphere: a dark body, then fills of low alpha that shrink toward the top left (a lit glass), then the rim.
        circle(ctx, cx, cy, r)
        ctx.fillStyle = Qt.alpha(Kirigami.Theme.backgroundColor, 0.85)
        ctx.fill()
        for (let k = 0; k < 8; k++) {
            const f = 1 - k * 0.11
            circle(ctx, cx - r * 0.2 * (k / 8), cy - r * 0.25 * (k / 8), r * f)
            ctx.fillStyle = Qt.alpha(c, offline ? 0.03 : 0.07 + 0.01 * k)
            ctx.fill()
        }
        circle(ctx, cx, cy, r)
        ctx.lineWidth = Math.max(1, size / 70)
        ctx.strokeStyle = Qt.alpha(c, offline ? 0.35 : 0.85)
        ctx.stroke()
        circle(ctx, cx - r * 0.35, cy - r * 0.4, r * 0.18)
        ctx.fillStyle = Qt.rgba(1, 1, 1, offline ? 0.05 : 0.18)
        ctx.fill()

        // The waveform inside: the last 32 values, kept inside the sphere by the amplitude (no clip).
        const m = 32
        const inner = OrbJs.ringValues(samples, m)
        ctx.lineWidth = Math.max(1, size / 110)
        ctx.strokeStyle = Qt.alpha(c, offline ? 0.3 : 0.9)
        ctx.beginPath()
        for (let i = 0; i < m; i++) {
            const x = cx - r * 0.8 + (i / (m - 1)) * r * 1.6
            const y = cy + ((i % 2) ? 1 : -1) * inner[i] * r * 0.5
            if (i === 0)
                ctx.moveTo(x, y)
            else
                ctx.lineTo(x, y)
        }
        ctx.stroke()
    }
}
