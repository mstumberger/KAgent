.pragma library
// The orb's drawing rules: pure functions, no QML object, no Qt global, so that node can run them
// (scripts/test-plasmoid-orb.mjs). The drawing itself is Orb.qml.

function clamp01(v) {
    const n = Number(v)
    if (!(n > 0))
        return 0         // NaN, negative, undefined
    return n > 1 ? 1 : n
}

// The level after one poll: the highest rms of the frames, rising fast (0.5 per tick) and falling slowly (0.12 per tick).
function smoothLevel(prev, frames) {
    let target = 0
    for (const f of (frames || []))
        target = Math.max(target, clamp01(f && f.rms))
    const p = clamp01(prev)
    const rate = target > p ? 0.5 : 0.12
    return clamp01(p + (target - p) * rate)
}

// Who spoke in the newest frame; the last speaker stays when no frame came.
function whoOf(frames, prev) {
    if (frames && frames.length > 0) {
        const w = frames[frames.length - 1].who
        if (w === "user" || w === "assistant")
            return w
    }
    return prev === "user" || prev === "assistant" ? prev : ""
}

// Exactly n values 0..1: the newest n samples (numbers or {v}), the newest last, zeros at the old end.
function ringValues(samples, n) {
    const out = new Array(n).fill(0)
    const list = samples || []
    const take = Math.min(n, list.length)
    for (let i = 0; i < take; i++) {
        const s = list[list.length - take + i]
        out[n - take + i] = clamp01(s !== null && typeof s === "object" ? s.v : s)
    }
    return out
}

// The sphere's radius (as web/src/voice/Orb.tsx), always leaving room for the corona.
function radius(size, level, breath) {
    return Math.min(size * (0.27 + 0.07 * clamp01(level) + breath), size / 2 - size * 0.17)
}

// The slow breathing of the sphere: 0 with reduced motion.
function breath(tSecs, state, reduce) {
    if (reduce)
        return 0
    const amp = state === "listening" || state === "speaking" ? 0.025 : 0.012
    return amp * Math.sin(tSecs * 2)
}

// Which colour the orb takes: approval wins over the speaker, offline wins over everything.
function colorKey(state, who) {
    if (state === "offline")
        return "offline"
    if (state === "approval")
        return "approval"
    if (who === "user" || who === "assistant")
        return who
    return "idle"
}
