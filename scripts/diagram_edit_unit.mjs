// Unit checks of the pure parts of editing a diagram of an answer (diagrams.md section 13): the difference, on the fixture the daemon's
// test reads too, and what may be drawn. Run by scripts/diagram_edit_web.py with node; the TypeScript is loaded by vite. One
// "PASS name" or "FAIL name" line for each check.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { runnerImport } from "../web/node_modules/vite/dist/node/index.js";

const load = async (path) => (await runnerImport(fileURLToPath(new URL(`../web/src/${path}`, import.meta.url)), { configFile: false, logLevel: "error" })).module;
const { diagramDiff } = await load("components/diagram/edit/diff.ts");
const M = await load("components/diagram/edit/model.ts");
const cases = JSON.parse(readFileSync(new URL("fixtures/diagram-diff.json", import.meta.url), "utf8"));

const check = (name, got, want = true) => {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  console.log(`${ok ? "PASS" : "FAIL"} edit unit: ${name}${ok ? "" : ` got ${JSON.stringify(got)}`}`);
};

check("the fixture has cases", cases.length >= 7);
for (const c of cases) check(`the difference: ${c.name}`, diagramDiff(c.before, c.after), c.changes);

const box = (id, label = id, more = {}) => ({ id, label, kind: "step", ...more });
const wire = (from, to) => ({ from, to, kind: "normal" });
const many = (n) => ({ nodes: Array.from({ length: n }, (_, i) => box(`n${i + 1}`)), edges: [] });
const two = { nodes: [box("a"), box("b")], edges: [wire("a", "b"), wire("a", "a")] };

check("a 41st box is not added", M.addNode(many(40), many(40)), null);
check("a new box takes an id neither drawing uses", M.addNode({ nodes: [box("n1")], edges: [] }, { nodes: [box("n2")], edges: [] }).id, "n3");
check("a 61st wire is refused", M.wireRefusal({ nodes: two.nodes, edges: Array(60).fill(wire("a", "b")) }, "a", "b"), M.TOO_MANY_EDGES);
check("a second wire from a box to itself is refused", M.wireRefusal(two, "a", "a"), "A box has at most one wire to itself.");
check("and nothing is drawn", M.addWire(two, "a", "a"), two);
check("the last box stays", M.remove(two, ["a", "b"], []), { d: { nodes: [box("a")], edges: [wire("a", "a")] }, refused: "A diagram has at least one box." });
check("a box takes its wires", M.remove(two, ["b"], []).d.edges, [wire("a", "a")]);
check("an empty label is refused", M.changeNode(two, "a", { label: "  " }).refused, "Label: 1 to 60 characters.");
check("a long label is refused", M.changeNode(two, "a", { label: "x".repeat(61) }).refused, "Label: 61 characters, at most 60.");
check("characters are counted, not code units", M.changeNode(two, "a", { label: "\u{1f600}".repeat(60) }).refused, "");
check("a direction override is refused", M.changeWire(two, 0, { label: "a\u202eb" }).refused, "Label: no control characters or text-direction overrides.");
check("an empty wire label is no label", M.changeWire({ nodes: two.nodes, edges: [{ ...wire("a", "b"), label: "x" }] }, 0, { label: "" }).d.edges, [wire("a", "b")]);
const eight = { nodes: [...Array.from({ length: 8 }, (_, i) => box(`g${i}`, "g", { group: `G${i}` })), box("z")], edges: [] };
check("a ninth group is refused", M.changeNode(eight, "z", { group: "G9" }).refused, "A diagram has at most 8 groups.");
