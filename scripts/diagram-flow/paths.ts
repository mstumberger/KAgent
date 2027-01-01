// What stays lit, the arrow keys and the page's own check of a stored flow (diagrams.md sections 9.1 and 9.5), without a browser.
import { parseDiagram } from "../../web/src/components/diagram/data";
import { goTo } from "../../web/src/components/diagram/flow/keys";
import { layoutFlow } from "../../web/src/components/diagram/flow/layout";
import { between, choose, litBy, reach, shortest } from "../../web/src/components/diagram/flow/paths";
import type { Flow } from "../../web/src/components/diagram/flow/types";

type Check = (name: string, ok: boolean) => void;

const node = (id: string) => ({ id, label: id.toUpperCase(), kind: "step" as const });
const arrow = (pair: string) => ({ from: pair[0], to: pair[1], kind: "normal" as const });
const flow = (ids: string, pairs: string[]): Flow => ({ title: "t", type: "flow", evidence: "illustrative", nodes: [...ids].map(node), edges: pairs.map(arrow) });
const said = (set: Set<string | number>) => [...set].sort().join("");

export function testPaths(check: Check) {
  // a -> b -> c -> d, a -> e -> d, b -> b, a second a -> b, f alone, and g <-> h.
  const f = flow("abcdefgh", ["ab", "bc", "cd", "ae", "ed", "bb", "ab", "gh", "hg"]);
  check("before and after a node", said(reach(f, "c", true)) === "abc" && said(reach(f, "c", false)) === "cd");
  const c = litBy(f, { node: "c" });
  check("a chosen node lights what is before and after it, and their arrows", said(c.nodes) === "abcd" && said(c.edges) === "01256" && c.words === "C: 2 before it, 1 after it");
  check("a walk through a loop ends", said(reach(f, "g", false)) === "gh" && litBy(f, { node: "g" }).words === "G: 1 before it, 1 after it");
  check("the shortest path along the arrows", shortest(f, "a", "d")?.join("") === "aed" && shortest(f, "d", "a") === null);
  check("a path in whichever direction there is one", between(f, "d", "a")?.join("") === "aed" && between(f, "a", "f") === null);
  const p = litBy(f, { from: "a", to: "c" });
  check("a path lights its nodes and every arrow of its steps, no loop", said(p.nodes) === "abc" && said(p.edges) === "016" && p.words === "Path from A to C: 2 steps");
  check("one step is said in the singular", litBy(f, { from: "a", to: "b" }).words === "Path from A to B: 1 step");

  const one = choose(f, null, "d").choice;
  const two = choose(f, one, "a");
  check("a second node makes a path from the first of the two along the arrows", JSON.stringify(two.choice) === JSON.stringify({ from: "a", to: "d" }) && two.note === "");
  const none = choose(f, one, "f");
  check("no path: it says so and the second node is the chosen one", JSON.stringify(none.choice) === '{"node":"f"}' && none.note === "No path between D and F. ");
  check("the same node, either end of a path and the background clear", choose(f, one, "d").choice === null && choose(f, two.choice, "a").choice === null && choose(f, two.choice, "d").choice === null && choose(f, one, null).choice === null);
  check("after a path another node starts again", JSON.stringify(choose(f, two.choice, "c").choice) === '{"node":"c"}');

  const boxes = layoutFlow(f).nodes;
  const y = new Map(boxes.map((b) => [b.id, b.y]));
  check("the down key goes to a lower node", y.get(goTo(boxes, "a", "ArrowDown")!)! > y.get("a")!);
  const seen = new Set<string>();
  for (let at = goTo(boxes, "a", "Home")!; !seen.has(at); at = goTo(boxes, at, "ArrowRight")!) seen.add(at);
  const downs = new Set<string>(seen);
  for (const from of seen) for (const key of ["ArrowDown", "ArrowUp", "ArrowLeft"]) downs.add(goTo(boxes, from, key)!);
  check("the arrow keys reach every node", boxes.every((b) => goTo(boxes, "a", "Home") === b.id || downs.has(b.id) || boxes.some((o) => ["ArrowRight", "ArrowDown", "ArrowUp", "ArrowLeft"].some((k) => goTo(boxes, o.id, k) === b.id))));
  check("another key goes nowhere", goTo(boxes, "a", "x") === null && goTo(boxes, "a", "constructor") === null);

  const stored = (nodes: unknown[], edges: unknown[]) => parseDiagram({ version: 1, title: "t", type: "flow", evidence: "measured", nodes, edges });
  const many = (n: number, more: (k: number) => object = () => ({})) => Array.from({ length: n }, (_, k) => ({ id: `n${k}`, label: "x".repeat(60), kind: "step", ...more(k) }));
  const lines = (n: number, extra: object = {}) => Array.from({ length: n }, () => ({ from: "n0", to: "n1", kind: "normal", ...extra }));
  check("stored: the limits are taken", !!stored(many(40, (k) => ({ group: `g${k % 8}`, sub: "s".repeat(40) })), lines(60, { label: "l".repeat(60) })) && !!stored(many(1), []));
  const refused: [string, unknown[], unknown[]][] = [
    ["no node", [], []], ["41 nodes", many(41), []], ["61 arrows", many(2), lines(61)], ["a ninth group", many(9, (k) => ({ group: `g${k}` })), []],
    ["a second loop", many(1), [{ from: "n0", to: "n0", kind: "normal" }, { from: "n0", to: "n0", kind: "normal" }]],
    ["an id twice", many(2, () => ({ id: "a" })), []], ["an id with a space", many(1, () => ({ id: "a b" })), []], ["an unknown end", many(1), lines(1)],
    ["a long label", many(1, () => ({ label: "x".repeat(61) })), []], ["an empty label", many(1, () => ({ label: " " })), []],
    ["a long sub", many(1, () => ({ sub: "x".repeat(41) })), []], ["a long group", many(1, () => ({ group: "x".repeat(41) })), []],
    ["a long arrow label", many(2), lines(1, { label: "x".repeat(61) })], ["a kind of node", many(1, () => ({ kind: "constructor" })), []],
    ["a kind of arrow", many(2), lines(1, { kind: "up" })],
  ];
  for (const [name, n, e] of refused) check(`stored: ${name} is not drawn`, stored(n, e) === null);
}
