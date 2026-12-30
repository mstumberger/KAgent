"""The layout of diagrams (diagrams.md section 5) without a browser: the pure functions of web/src/components/diagram, built by vite and run by node
(scripts/test-diagram-web.py imports this)."""
import os, subprocess, tempfile, shutil

ENTRY = r"""
import { parseDiagram, type Sequence, type Waterfall } from "../src/components/diagram/data";
import { describeSequence, layoutSequence } from "../src/components/diagram/sequence";
import { describeWaterfall, formatTime, layoutWaterfall, niceStep, order } from "../src/components/diagram/waterfall";
import { cells, fit, widthOf, wrap } from "../src/components/diagram/text";
import { forgottenDiagrams } from "../src/components/diagram/forgotten";

let failed = 0;
const check = (name: string, ok: boolean) => console.log((ok ? "PASS " : "FAIL ") + "layout: " + name);
const word = (n: number, i: number) => ("w" + i + " ").repeat(n).slice(0, n);

const actors = (n: number) => Array.from({ length: n }, (_, i) => ({ id: "a" + i, label: word(60, i), sub: word(40, i) }));
const limits: Sequence = { type: "sequence", title: "t", evidence: "measured", actors: actors(12),
  messages: Array.from({ length: 40 }, (_, i) => ({ from: "a" + (i % 12), to: "a" + ((i + (i % 3 ? 1 : 0)) % 12), label: i % 2 ? word(60, i) : "x".repeat(60), kind: (["call", "return", "async", "fail"] as const)[i % 4] })) };
for (const width of [200, 700, 1280]) {
  const l = layoutSequence(limits, width);
  check(`${width}: every message row is below the one before, so no label covers another`, l.rows.every((r, i) => i === 0 || r.top >= l.rows[i - 1].bottom));
  check(`${width}: a message label takes at most three lines`, l.rows.every((r) => r.lines.length >= 1 && r.lines.length <= 3));
  check(`${width}: a label between two actors fits between their lifelines`, l.rows.filter((r) => !r.self).every((r) => r.lines.every((t) => widthOf(t) <= Math.abs(r.x2 - r.x1) - 8)));
  check(`${width}: an actor's name fits its box, in at most three lines`, l.actors.every((a) => a.label.length <= 3 && a.label.every((t) => widthOf(t) <= a.w - 4) && a.sub.every((t) => widthOf(t) <= a.w - 4)));
  check(`${width}: actor boxes do not overlap`, l.actors.every((a, i) => i === 0 || a.x >= l.actors[i - 1].x + l.actors[i - 1].w));
  check(`${width}: nothing is drawn past the canvas`, l.rows.every((r) => r.lines.every((t) => (r.self ? r.labelX + widthOf(t) : r.labelX + widthOf(t) / 2) <= l.width)) && l.actors.every((a) => a.x + a.w <= l.width));
}
const two: Sequence = { type: "sequence", title: "t", evidence: "illustrative", actors: actors(2).map((a) => ({ ...a, label: "api", sub: undefined })), messages: [{ from: "a0", to: "a1", label: "q", kind: "call" }, { from: "a1", to: "a1", label: "think", kind: "call" }, { from: "a1", to: "a0", label: "no", kind: "fail" }] };
check("a small sequence keeps its natural width in a wide column", layoutSequence(two, 1280).width < 500);
check("a self message is a loop on its own lifeline", layoutSequence(two, 700).rows[1].self && layoutSequence(two, 700).rows[1].x1 === layoutSequence(two, 700).rows[1].x2);
check("the description numbers the messages and says the kind", describeSequence(two) === "1. api to api: q\n2. api to api: think\n3. api to api: no (failed)");
check("the layout is a pure function", JSON.stringify(layoutSequence(limits, 700)) === JSON.stringify(layoutSequence(limits, 700)));

check("ticks step by 1, 2 or 5", [0.7, 1, 1.2, 3, 7, 11, 0.04, 2500].map(niceStep).join(" ") === "1 1 2 5 10 20 0.05 5000");
check("a time is written with its unit", formatTime(1240.4, "ms") === "1240 ms" && formatTime(1.5, "s") === "1.5 s" && formatTime(12.34, "us") === "12.3 µs");
const spans: Waterfall = { type: "waterfall", title: "t", evidence: "measured", unit: "ms", spans: [
  { id: "c2", name: "second child", start: 40, end: 40, parent: "r", status: "error" },
  { id: "r", name: "root", start: 10, end: 100, status: "ok" },
  { id: "c1", name: "first child", start: 20, end: 30, parent: "r", status: "cancelled" },
  { id: "g", name: "grandchild", start: 21, parent: "c1", status: "running" },
  { id: "r2", name: "earlier root", start: 0, end: 5, status: "ok" },
] };
check("children are under their parent by start", order(spans.spans).map((o) => o.span.id + o.depth).join(" ") === "r20 r0 c11 g2 c21");
const w = layoutWaterfall(spans, 700);
check("the total is the wall clock from the first start to the last end, never a sum", w.total === "total at least 100 ms");
check("a bar is at least 2 px wide", w.rows.every((r) => r.barW >= 2) && w.rows[4].barW === 2);
check("a running span is open and says at least", w.rows[3].open && w.rows[3].duration === "at least 79 ms");
check("a status has a mark beside the bar and words for a screen reader", w.rows[4].duration.startsWith("✕") && w.rows[2].duration.startsWith("⊘") && w.rows[4].words.includes("failed") && describeWaterfall(w).includes("still running"));
check("a span with children is outlined", w.rows[1].parent && w.rows[2].parent && !w.rows[0].parent);
check("the ticks are linear and cover the spans", w.ticks.every((t, i) => i === 0 || Math.abs(t.x - w.ticks[i - 1].x - (w.ticks[1].x - w.ticks[0].x)) < 0.001) && w.ticks[0].x <= w.rows[0].barX && w.ticks[w.ticks.length - 1].x >= w.rows[1].barX + w.rows[1].barW - 0.001);
const many: Waterfall = { type: "waterfall", title: "t", evidence: "measured", unit: "us", spans: Array.from({ length: 200 }, (_, i) => ({ id: "s" + i, name: i % 2 ? "x".repeat(60) : word(60, i), start: i * 1e7, end: i * 1e7 + 5e6, parent: i ? "s" + (i - 1) : undefined, status: "ok" as const })) };
for (const width of [700, 1280]) {
  const l = layoutWaterfall(many, width);
  check(`${width}: 200 spans are rows below each other`, l.rows.length === 200 && l.rows.every((r, i) => i === 0 || r.top >= l.rows[i - 1].top + l.rows[i - 1].height));
  check(`${width}: names end before the axis starts, even nested 200 deep`, l.rows.every((r) => r.name.length <= 3 && r.name.every((t) => r.nameX + widthOf(t) <= l.plotX)));
  check(`${width}: tick labels do not touch`, l.ticks.every((t, i) => i === 0 || t.x - l.ticks[i - 1].x >= (widthOf(t.label) + widthOf(l.ticks[i - 1].label)) / 2 + 4));
  check(`${width}: nothing is drawn past the canvas`, l.rows.every((r) => r.durationX + widthOf(r.duration) <= l.width && r.barX + r.barW <= l.width));
}
check("one span of no length still has an axis", layoutWaterfall({ ...many, spans: [{ id: "a", name: "a", start: 5, end: 5, status: "ok" }] }, 700).ticks.length >= 2);

// Times far from zero, very close together or at the limit: the axis ends, every number is finite, no two ticks read the same.
const times: [string, [number, number][]][] = [["offset", [[1000, 1003], [1001, 1002.5]]], ["tight", [[120, 121.5]]], ["tighter", [[250000, 250000.4]]], ["no length", [[1e12, 1e12]]],
  ["the limit", [[0, 1e12]]], ["the end of the limit", [[1e12 - 1, 1e12]]], ["the smallest", [[0, 5e-324]]], ["small", [[0, 0.004]]], ["zero", [[0, 0]]], ["an hour", [[0, 3600000]]]];
for (const [name, list] of times) for (const width of [320, 700, 1280]) {
  const l = layoutWaterfall({ ...many, spans: list.map(([start, end], i) => ({ id: "s" + i, name: "n", start, end, status: "ok" as const })) }, width);
  check(`${width}: times (${name}): every position is a number inside the canvas`, [...l.ticks.map((t) => t.x), ...l.rows.flatMap((r) => [r.barX, r.barX + r.barW])].every((x) => Number.isFinite(x) && x >= 0 && x <= l.width));
  check(`${width}: times (${name}): the ticks read differently and do not touch`, l.ticks.length >= 2 && l.ticks.length < 40 && l.ticks.every((t, i) => i === 0 || (t.label !== l.ticks[i - 1].label && t.x - l.ticks[i - 1].x >= (widthOf(t.label) + widthOf(l.ticks[i - 1].label)) / 2 + 4)));
}

check("a long word is broken, never cut", wrap("x".repeat(60), 25).join("") === "x".repeat(60) && wrap("x".repeat(60), fit("x".repeat(60), 8, 3)).length <= 3);
check("a wide character takes two cells", cells("漢字ab") === 6);

const raw = { version: 1, title: "t", type: "sequence", evidence: "measured", actors: [{ id: "a", label: "A" }, { id: "b", label: "B" }], messages: [{ from: "a", to: "b", label: "x", kind: "call" }] };
const rawFalls = { version: 1, title: "t", type: "waterfall", evidence: "measured", unit: "ms", spans: [{ id: "a", name: "a", start: 0, end: 1, status: "ok" }] };
check("the stored form is read", parseDiagram(raw) !== null && parseDiagram(rawFalls) !== null);
const bad: unknown[] = [null, "x", [], {}, { ...raw, version: 2 }, { ...raw, type: "flow" }, { ...raw, evidence: "constructor" }, { ...raw, actors: [raw.actors[0]] },
  { ...raw, messages: [{ ...raw.messages[0], to: "zz" }] }, { ...raw, messages: [{ ...raw.messages[0], kind: "x\" onload=\"y" }] }, { ...raw, messages: [] },
  { ...rawFalls, unit: "h" }, { ...rawFalls, spans: [{ ...rawFalls.spans[0], parent: "a" }] }, { ...rawFalls, spans: [{ ...rawFalls.spans[0], end: -1 }] }, { ...rawFalls, spans: [{ ...rawFalls.spans[0], end: 1.7e308 }] },
  { ...rawFalls, spans: [{ ...rawFalls.spans[0], end: undefined }] }, { ...rawFalls, spans: [{ ...rawFalls.spans[0], status: "evil" }] }];
const mark = (n: number) => `::diagram{id="s/${n}"}`;
const u = (content = "draw", via?: string) => ({ role: "user" as const, content, via });
const made = (n: number, isError = false) => ({ role: "tool" as const, toolName: "diagram_show", content: isError ? "not done" : mark(n) + "\nPut this line", isError });
const says = (content: string) => ({ role: "assistant" as const, content });
const lost = (list: object[], running = false) => JSON.stringify([...forgottenDiagrams(list as never, running)]);
check("a diagram its answer places is not drawn twice", lost([u(), made(1), says(`Here:\n\n${mark(1)}\n\nDone.`)]) === "[]");
check("a marker that lost its colons, is missing, stands in a sentence or in a code block: drawn under the answer", [mark(1).slice(2), "Done.", `see ${mark(1)} here`, "```\n" + mark(1) + "\n```"].every((t) => lost([u(), made(1), says(t)]) === '[[2,["s/1"]]]'));
check("while the turn runs nothing is added, and it is once it ended", lost([u(), made(1), says("wait")], true) === "[]" && lost([u(), made(1), says("wait")]) !== "[]");
check("an earlier turn keeps its own while a new one runs", lost([u(), made(1), says("one"), u(), made(2)], true) === '[[2,["s/1"]]]');
check("a note of the daemon does not end the turn", lost([u(), made(1), u("n", "note"), says(mark(1))]) === "[]");
check("only the one left out is added; a refused call and another tool's text add nothing", lost([u(), made(1), made(2), made(3, true), { ...made(4), toolName: "shell" }, says(mark(2))]) === '[[5,["s/1"]]]');
check("a turn without an answer shows it after its last message", lost([u(), made(1)]) === '[[1,["s/1"]]]');

check("anything else is refused", bad.every((b) => parseDiagram(b) === null));
"""


def run(results, root):
    """The checks of ENTRY as entries of `results`."""
    out = tempfile.mkdtemp(prefix=".dg-test.", dir=f"{root}/web")
    try:
        with open(f"{out}/entry.ts", "w") as f:
            f.write(ENTRY)
        subprocess.run([f"{root}/web/node_modules/.bin/vite", "build", "--ssr", f"{out}/entry.ts", "--outDir", f"{out}/dist", "--logLevel", "error"], cwd=f"{root}/web", check=True, timeout=120)
        entry = next(f for f in os.listdir(f"{out}/dist") if f.startswith("entry."))
        said = subprocess.run(["node", f"{out}/dist/{entry}"], capture_output=True, text=True, timeout=60)
        lines = [l for l in said.stdout.splitlines() if l.startswith(("PASS ", "FAIL "))]
        for line in lines:
            results[line[5:]] = line.startswith("PASS ")
        results["layout: the checks ran to the end"] = said.returncode == 0 and len(lines) > 30
        if said.returncode:
            print(said.stderr[-3000:])
    finally:
        shutil.rmtree(out, ignore_errors=True)
