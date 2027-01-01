// The checker has to fail: a good small layout by hand, and the same one broken on purpose, one rule at a time.
import type { Flow, FlowLayout } from "../../web/src/components/diagram/flow/types";
import { checkFlow, type Rule } from "./check";

const flow: Flow = {
  title: "t", type: "flow", evidence: "measured",
  nodes: [{ id: "a", label: "A", kind: "step", group: "g" }, { id: "b", label: "B", kind: "step" }, { id: "c", label: "C", sub: "s", kind: "step", group: "g" }, { id: "d", label: "D", kind: "step", group: "h" }],
  edges: [{ from: "a", to: "c", label: "x", kind: "normal" }, { from: "b", to: "d", label: "y", kind: "normal" }, { from: "b", to: "b", kind: "normal" }],
};
const good = (): FlowLayout => ({
  width: 440, height: 340,
  nodes: [{ id: "a", x: 20, y: 40, w: 100, h: 40, lines: ["A"], subLines: [] }, { id: "b", x: 220, y: 40, w: 100, h: 40, lines: ["B"], subLines: [] },
    { id: "c", x: 20, y: 240, w: 100, h: 40, lines: ["C"], subLines: ["s"] }, { id: "d", x: 220, y: 240, w: 100, h: 40, lines: ["D"], subLines: [] }],
  edges: [{ index: 0, points: [{ x: 70, y: 80 }, { x: 70, y: 240 }], label: { x: 60, y: 150, w: 20, h: 16, lines: ["x"] } },
    { index: 1, points: [{ x: 270, y: 80 }, { x: 270, y: 110 }, { x: 250, y: 110 }, { x: 250, y: 240 }], label: { x: 240, y: 150, w: 20, h: 16, lines: ["y"] } },
    { index: 2, points: [{ x: 320, y: 50 }, { x: 340, y: 50 }, { x: 340, y: 70 }, { x: 320, y: 70 }] }],
  groups: [{ id: "g", x: 10, y: 10, w: 130, h: 290, title: { x: 20, y: 15, w: 20, h: 16, lines: ["g"] } }, { id: "h", x: 200, y: 200, w: 140, h: 100, title: { x: 205, y: 205, w: 20, h: 16, lines: ["h"] } }],
});

/** What is wrong, how it is broken, and the rules that must speak (others may too). */
const CASES: [string, (l: FlowLayout) => void, Rule[]][] = [
  ["a missing node", (l) => { l.nodes.pop(); }, ["missing"]],
  ["a missing edge", (l) => { l.edges.pop(); }, ["missing"]],
  ["a missing group", (l) => { l.groups.pop(); }, ["missing"]],
  ["an edge drawn twice", (l) => { l.edges.push(l.edges[2]); }, ["missing"]],
  ["a missing label", (l) => { delete l.edges[0].label; }, ["text"]],
  ["a label that was cut", (l) => { l.nodes[2].subLines = []; }, ["text"]],
  ["a number that is none", (l) => { l.nodes[1].x = NaN; }, ["notFinite"]],
  ["a box without a width", (l) => { l.edges[0].label!.w = 0; }, ["notFinite"]],
  ["a node outside the picture", (l) => { l.width = 300; }, ["outside"]],
  ["two nodes on each other", (l) => { l.nodes[1].x = 110; }, ["nodeOverlap"]],
  ["two groups on each other", (l) => { l.groups[1].x = 130; }, ["groupOverlap"]],
  ["a foreign node in a group", (l) => { l.groups[1].y = 60; }, ["wrongGroup"]],
  ["a node that sticks out of its group", (l) => { l.groups[0].h = 250; }, ["wrongGroup"]],
  ["two labels on each other", (l) => { l.edges[0].label!.w = 190; }, ["labelOverlap"]],
  ["a label on a node", (l) => { l.edges[0].label!.y = 70; }, ["labelOnNode"]],
  ["a label across a frame", (l) => { l.edges[0].label!.w = 100; }, ["labelOnFrame"]],
  ["a label away from its line", (l) => { l.edges[1].label!.x = 300; }, ["labelOffLine"]],
  ["a line through a foreign node", (l) => { l.edges[1].points = [{ x: 220, y: 60 }, { x: 5, y: 60 }, { x: 5, y: 260 }, { x: 220, y: 260 }]; }, ["lineThroughNode"]],
  ["a line through its own node", (l) => { l.edges[1].points[0] = { x: 270, y: 40 }; }, ["lineThroughNode", "looseEnd"]],
  ["a line under another's label", (l) => { l.edges[1].points = [{ x: 270, y: 80 }, { x: 270, y: 158 }, { x: 65, y: 158 }, { x: 65, y: 200 }, { x: 250, y: 200 }, { x: 250, y: 240 }]; }, ["lineUnderLabel"]],
  ["two lines on each other", (l) => { l.edges[1].points = [{ x: 270, y: 80 }, { x: 270, y: 110 }, { x: 72, y: 110 }, { x: 72, y: 140 }, { x: 250, y: 140 }, { x: 250, y: 240 }]; }, ["sharedRun"]],
  ["a slanted line", (l) => { l.edges[1].points[1].x = 272; }, ["slanted"]],
  ["a line that ends in the air", (l) => { l.edges[0].points[1].y = 236; }, ["looseEnd"]],
  ["a line that ends at a corner", (l) => { l.edges[0].points = [{ x: 25, y: 80 }, { x: 25, y: 240 }]; }, ["nearCorner"]],
  ["a line in the wrong direction", (l) => { l.edges[0].points.reverse(); }, ["looseEnd"]],
];

export function testChecker(check: (name: string, ok: boolean) => void) {
  const clean = checkFlow(flow, good());
  check("the checker passes a good layout", clean.broken.length === 0 && clean.crossings === 0 && clean.bends === 4);
  for (const [name, spoil, rules] of CASES) {
    const l = good();
    spoil(l);
    const said = new Set(checkFlow(flow, l).broken.map((b) => b.rule));
    check(`the checker fails on ${name}`, rules.every((r) => said.has(r)));
  }
  const crossing = good();
  crossing.edges[1].points = [{ x: 270, y: 80 }, { x: 270, y: 110 }, { x: 50, y: 110 }, { x: 50, y: 130 }, { x: 250, y: 130 }, { x: 250, y: 240 }];
  check("the checker counts crossings and does not refuse them", checkFlow(flow, crossing).crossings === 2);
}
