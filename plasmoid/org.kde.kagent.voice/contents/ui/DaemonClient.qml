// The widget's link to kagentd: the token, the polling and the commands. No drawing here.
//
// Only loopback: the address is always 127.0.0.1 and only the port is configurable. The token is read from
// the owner's token file (0600) by `cat`; its path (never the token) is on the command line. The token is
// sent only in an Authorization header, never in an address, a log line or a label.
// Polling instead of a WebSocket: the QtWebSockets QML module is not part of a default Plasma install.
import QtQuick
import org.kde.plasma.plasmoid
import org.kde.plasma.plasma5support as P5Support
import "orb.js" as OrbJs

Item {
    id: client

    readonly property string baseUrl: "http://127.0.0.1:" + Plasmoid.configuration.port
    property string token: ""
    // speaking|listening|thinking|tool|approval|idle|offline (offline: the daemon cannot be reached or no token)
    property string agentState: "offline"
    property string detail: ""
    property int seq: 0
    property bool busy: false
    property int failures: 0
    property var samples: []
    // The orb: the loudness of the last poll, smoothed (0..1), and who spoke last ("user", "assistant" or "").
    property real level: 0
    property string levelWho: ""
    property int alertsOpen: 0
    // The running screen watch (screen-watch.md): the minutes left (0: none runs) and its goal.
    property int watchMinutes: 0
    property string watchGoal: ""
    // The daemon's own voice session (voice-audio.md section 6): GET /api/voice/state.
    property bool voiceRunning: false
    property bool voiceMuted: false
    // The last sentence a command was refused with (plain text, shortened), "" when the last one worked.
    property string notice: ""
    readonly property int maxSamples: 256
    readonly property bool connected: token !== "" && failures === 0 && agentState !== "offline"

    function expandPath(p) {
        // The executable engine runs through a shell: a path with a control character is refused, the rest is quoted.
        if (/[\u0000-\u001f]/.test(p))
            return "''"
        const rest = p.startsWith("~/") ? p.slice(2) : p
        const quoted = "'" + rest.replace(/'/g, "'\\''") + "'"
        return p.startsWith("~/") ? "\"$HOME\"/" + quoted : quoted
    }

    P5Support.DataSource {
        id: shell
        engine: "executable"
        connectedSources: []
        onNewData: (source, data) => {
            disconnectSource(source)
            const t = (data["stdout"] || "").trim()
            if (/^[0-9a-f]{32,128}$/.test(t)) {
                client.token = t
                client.failures = 0
            } else {
                client.token = ""
                client.agentState = "offline"
            }
        }
    }

    function loadToken() {
        shell.connectSource("cat " + expandPath(Plasmoid.configuration.tokenPath) + " 2>/dev/null")
    }

    Connections {
        target: Plasmoid.configuration
        function onTokenPathChanged() { client.loadToken() }
        function onPortChanged() { client.seq = 0; client.loadToken() }
    }

    function request(method, path, onDone, body) {
        const xhr = new XMLHttpRequest()
        xhr.open(method, baseUrl + path)
        xhr.setRequestHeader("Authorization", "Bearer " + token)
        if (body !== undefined)
            xhr.setRequestHeader("Content-Type", "application/json")
        xhr.timeout = 2000
        xhr.onreadystatechange = function () {
            if (xhr.readyState === XMLHttpRequest.DONE)
                onDone(xhr)
        }
        xhr.send(body === undefined ? undefined : JSON.stringify(body))
    }

    function parse(xhr) {
        try { return JSON.parse(xhr.responseText) } catch (e) { return null }
    }

    function pushSamples(frames) {
        // A fresh array each tick so `samplesChanged` fires and every Waveform repaints.
        const out = samples.slice(Math.max(0, samples.length - maxSamples))
        if (frames.length === 0) {
            out.push({ v: 0, who: "" })        // keep scrolling: silence
        } else {
            for (const f of frames)
                for (const v of f.bands)
                    out.push({ v: v, who: f.who })
        }
        if (out.length > maxSamples)
            out.splice(0, out.length - maxSamples)
        samples = out
    }

    function poll() {
        if (busy || token === "")
            return
        busy = true
        request("GET", "/api/voice/levels?since=" + seq, function (xhr) {
            busy = false
            const d = xhr.status === 200 ? parse(xhr) : null
            if (d) {
                failures = 0
                seq = d.seq < seq ? 0 : d.seq     // d.seq < seq: the daemon restarted
                agentState = d.state || "idle"
                detail = d.detail || ""
                level = OrbJs.smoothLevel(level, d.frames || [])
                levelWho = OrbJs.whoOf(d.frames || [], levelWho)
                pushSamples(d.frames || [])
            } else {
                failures += 1
                agentState = "offline"
                detail = ""
                level = 0
                voiceRunning = false
                alertsOpen = 0
                watchMinutes = 0
                if (xhr.status === 401)       // token rotated: re-read it
                    loadToken()
                pushSamples([])
            }
        })
    }

    function pollSlow() {
        if (token === "" || failures > 0)
            return
        request("GET", "/api/state", function (xhr) {
            const s = xhr.status === 200 ? parse(xhr) : null
            if (s)
                alertsOpen = s.alertsOpen || 0
        })
        request("GET", "/api/voice/state", function (xhr) {
            const s = xhr.status === 200 ? parse(xhr) : null
            voiceRunning = !!(s && s.running)
            voiceMuted = !!(s && s.muted)
        })
        request("GET", "/api/screen-watch", function (xhr) {
            const w = xhr.status === 200 ? parse(xhr) : null
            if (w && w.state === "watching") {
                watchMinutes = Math.max(1, Math.ceil((Date.parse(w.until) - Date.now()) / 60000))
                watchGoal = w.goal || ""
            } else {
                watchMinutes = 0
                watchGoal = ""
            }
        })
    }

    Timer {
        // Back off to 2 s while the daemon is unreachable.
        interval: client.failures > 3 ? 2000 : Math.round(1000 / Math.max(5, Math.min(30, Plasmoid.configuration.fps)))
        running: client.token !== ""
        repeat: true
        onTriggered: client.poll()
    }
    Timer {
        // Retry reading the token while it is missing (daemon not started yet).
        interval: 5000
        running: client.token === ""
        repeat: true
        triggeredOnStart: true
        onTriggered: client.loadToken()
    }
    Timer {
        interval: 2000
        running: client.token !== ""
        repeat: true
        triggeredOnStart: true
        onTriggered: client.pollSlow()
    }

    // A command: the answer of a refusal is shown as plain text, shortened; never anything else of the response.
    function command(path, body) {
        if (token === "")
            return
        request("POST", path, function (xhr) {
            if (xhr.status >= 200 && xhr.status < 300) {
                notice = ""
            } else {
                const d = parse(xhr)
                // api.md: errors are {"error": {"code", "message"}}
                const m = d && d.error && typeof d.error.message === "string" ? d.error.message : ""
                notice = (m !== "" ? m : (xhr.status === 0 ? "" : "HTTP " + xhr.status)).slice(0, 200)
            }
            pollSlow()
        }, body)
    }

    function stopAll() { command("/api/stop-all") }
    function demo() { command("/api/voice/demo") }
    function listen() { command("/api/voice/start", {}) }
    function stopListening() { command("/api/voice/stop") }
    function setMuted(on) { command("/api/voice/mute", {"on": on}) }
    // The daemon shows its own window (shell.md section 10.14): no address, so the token is never in one.
    function openUi() { command("/api/ui/window", {"mode": "full"}) }
}
