// The reader of Mermaid sources (docs/specs/diagrams.md section 12) and the rows of its notes and blocks, without a browser.
// scripts/diagram_mermaid_web.py builds this with vite and runs it with node.
import { parseDiagram, type Sequence } from "../../web/src/components/diagram/data";
import type { Flow } from "../../web/src/components/diagram/flow/types";
import { parseMermaid } from "../../web/src/components/diagram/mermaid";
import { describeSequence, layoutSequence } from "../../web/src/components/diagram/sequence";
import { widthOf } from "../../web/src/components/diagram/text";
import { REALISTIC } from "./fences";

let failed = 0;
let count = 0;
const check = (name: string, ok: boolean) => {
  count++;
  if (!ok) failed++;
  console.log((ok ? "PASS " : "FAIL ") + "mermaid: " + name);
};
const flow = (source: string) => {
  const d = parseMermaid(source);
  return d?.type === "flow" ? d : null;
};
const seq = (source: string) => {
  const d = parseMermaid(source);
  return d?.type === "sequence" ? d : null;
};
/** "a>b:label:kind" for every edge, "id:label:kind:group" for every node. */
const edges = (d: Flow | null) => d?.edges.map((e) => [`${e.from}>${e.to}`, e.label ?? "", e.kind].join(":")).join(" ");
const nodes = (d: Flow | null) => d?.nodes.map((n) => [n.id, n.label, n.kind, ...(n.group ? [n.group] : [])].join(":")).join(" ");
const messages = (d: Sequence | null) => d?.messages.map((m) => [`${m.from}>${m.to}`, m.label, m.kind].join(":")).join(" ");
const marks = (d: Sequence | null) => d?.marks?.map((m) => [m.before, m.kind, m.text, ...(m.side ? [m.side, ...m.actors!] : [])].join("|")).join(" ; ");
const F = (body: string) => `flowchart TD\n${body}`;
const S = (body: string) => `sequenceDiagram\n${body}`;

// Flowcharts.
const plain = flow(F("A --> B"));
check("a plain arrow, ids as labels, the default title", plain?.title === "Flowchart" && plain.evidence === "illustrative" && nodes(plain) === "A:A:step B:B:step" && edges(plain) === "A>B::normal");
for (const header of ["flowchart", "graph", "graph LR", "flowchart BT;", "graph RL", "flowchart TB"]) check(`header "${header}"`, edges(flow(`${header}\nA-->B`)) === "A>B::normal");
check("statements on the header's line", edges(flow("graph TD; A-->B; B-->C;")) === "A>B::normal B>C::normal");
const shapes: [string, string][] = [["[t]", "step"], ["(t)", "step"], ["([t])", "start"], ["[[t]]", "step"], ["[(t)]", "store"], ["((t))", "start"], ["{t}", "decision"], ["{{t}}", "step"], ["[/t/]", "step"], [">t]", "step"]];
for (const [shape, kind] of shapes) check(`shape ${shape}`, nodes(flow(F(`A${shape}`))) === `A:t:${kind}`);
for (const [shape, kind] of shapes) check(`shape ${shape} with quotes`, nodes(flow(F(`A${shape.replace("t", '"a [b] (c); |d|"')}`))) === `A:a [b] (c); |d|:${kind}`);
check("round brackets inside a square text", nodes(flow(F("A[call run()] --> B{ok (yes)?}"))) === "A:call run():step B:ok (yes)?:decision");
check("the last shape of a node wins", nodes(flow(F("A[one] --> B\nA{two}"))) === "A:two:decision B:B:step");
check("a chain", edges(flow(F("A --> B --> C"))) === "A>B::normal B>C::normal");
check("& on both sides", edges(flow(F("A & B --> C & D"))) === "A>C::normal A>D::normal B>C::normal B>D::normal");
for (const [link, kind] of [["-->", "normal"], ["--->", "normal"], ["-.->", "async"], ["-..->", "async"], ["==>", "normal"], ["====>", "normal"], ["--x", "fail"], ["---x", "fail"], ["--o", "normal"], ["-.-x", "fail"], ["==x", "fail"]]) {
  check(`link ${link}`, edges(flow(F(`A ${link} B`))) === `A>B::${kind}` && edges(flow(F(`A${link}B[x]`))) === `A>B::${kind}`);
}
for (const [link, kind] of [["-->|yes|", "normal"], ["--> |yes|", "normal"], ['-->|"yes"|', "normal"], ["-.->|yes|", "async"], ["==>|yes|", "normal"], ["--x|yes|", "fail"], ["-- yes -->", "normal"], ["-- yes --->", "normal"], ["-. yes .->", "async"], ["== yes ==>", "normal"], ['-- "yes" -->', "normal"], ["--yes-->", "normal"], ["-- yes --x", "fail"]]) {
  check(`link with text ${link}`, edges(flow(F(`A ${link} B`))) === `A>B:yes:${kind}`);
}
check("a text with a hyphen and a semicolon in it", edges(flow(F("A -- re-run; now --> B"))) === "A>B:re-run; now:normal");
check("a loop at a node", edges(flow(F("A -->|again| A"))) === "A>A:again:normal");
const grouped = flow(F("subgraph be [Back end]\n direction LR\n A --> B\nend\nsubgraph Data\n C[(DB)]\nend\nB --> C"));
check("subgraphs are groups", nodes(grouped) === "A:A:step:Back end B:B:step:Back end C:DB:store:Data" && edges(grouped) === "A>B::normal B>C::normal");
check("a subgraph with a quoted title", nodes(flow(F('subgraph "Front end"\nA\nend'))) === "A:A:step:Front end");
check("a node named before its subgraph joins it", nodes(flow(F("A --> B\nsubgraph g\nB\nend"))) === "A:A:step B:B:step:g");
check("look is skipped", edges(flow('%%{init: {"theme": "dark"}}%%\nflowchart LR\n%% note\nclassDef hot fill:#f96;\nA:::hot --> B\nclass A,B hot\nstyle A fill:#fff\nlinkStyle 0 stroke:#333;')) === "A>B::normal");
check("a directive over lines is skipped", edges(flow('%%{init: {\n"theme": "dark"\n}}%%\ngraph TD\nA-->B')) === "A>B::normal");
check("a title from front matter, its config skipped", flow('---\ntitle: "Release steps"\nconfig:\n  theme: dark\n---\nflowchart TD\nA-->B')?.title === "Release steps");
check("entities are decoded once and a break is a space", nodes(flow(F('A["say #quot;hi#quot; #35;1 &amp; &amp;lt; a<br>b<br/>c"]'))) === 'A:say "hi" #1 & &lt; a b c:step');
check("other tags stay text", nodes(flow(F("A[<b>bold</b> <script>x</script>]"))) === "A:<b>bold</b> <script>x</script>:step");
check("ids outside ours are renamed without mixing two up", edges(flow(F("né --> n1\nn1 --> né\nné --> n2[two]"))) === "n3>n1::normal n1>n3::normal n3>n2::normal");
check("ids with a dot and a hyphen stay", edges(flow(F("a.b-c --> d_1"))) === "a.b-c>d_1::normal");
check("CRLF lines", edges(flow("flowchart TD\r\nA-->B\r\n")) === "A>B::normal");

const chainOf = (n: number) => F(Array.from({ length: n - 1 }, (_, i) => `n${i} --> n${i + 1}`).join("\n"));
check("40 nodes are drawn, 41 are not", flow(chainOf(40))?.nodes.length === 40 && parseMermaid(chainOf(41)) === null);
check("60 edges are drawn, 61 are not", flow(F("A --> B\n".repeat(60)))?.edges.length === 60 && parseMermaid(F("A --> B\n".repeat(61))) === null);
const groupsOf = (n: number) => F(Array.from({ length: n }, (_, i) => `subgraph g${i}\nn${i}\nend`).join("\n"));
check("8 groups are drawn, 9 are not", flow(groupsOf(8)) !== null && parseMermaid(groupsOf(9)) === null);
check("a label of 60 is drawn, of 61 is not cut but refused", flow(F(`A[${"x".repeat(60)}]`)) !== null && parseMermaid(F(`A[${"x".repeat(61)}]`)) === null);
check("a source over 20000 characters is refused", flow(F("A-->B\n") + "%".repeat(19_000)) !== null && parseMermaid(F("A-->B\n") + "%".repeat(20_000)) === null);

const NOT: [string, string][] = [
  ["another type", "classDiagram\nA <|-- B"], ["a state diagram", "stateDiagram-v2\n[*] --> A"], ["nothing", ""], ["a header alone", "flowchart TD"], ["a header glued to text", "graphical\nA-->B"],
  ["an unknown direction", "flowchart XY\nA-->B"], ["an undirected link", F("A --- B")], ["an undirected dotted link", F("A -.- B")], ["an undirected thick link", F("A === B")], ["an undirected link with text", F("A -- x --- B")],
  ["a two-way arrow", F("A <--> B")], ["a two-way circle link", F("A o--o B")], ["an invisible link", F("A ~~~ B")], ["a link to nothing", F("A -->")], ["two texts on a link", F("A -- a -->|b| B")],
  ["an edge to a subgraph", F("subgraph g\nA\nend\nB --> g")], ["an edge from a subgraph", F("g --> B\nsubgraph g\nA\nend")], ["a nested subgraph", F("subgraph a\nsubgraph b\nA\nend\nend")],
  ["a subgraph left open", F("subgraph a\nA")], ["an end without a subgraph", F("A\nend")], ["an empty subgraph", F("A\nsubgraph g\nend")], ["a node in two subgraphs", F("subgraph a\nA\nend\nsubgraph b\nA\nend")],
  ["two subgraphs of one name", F("subgraph a [X]\nA\nend\nsubgraph b [X]\nB\nend")], ["a click", F('A-->B\nclick A "https://example.org"')], ["an icon", F("A[fa:fa-user Me]")], ["an image", F("A[<img src='x.png'>]")],
  ["a markdown string", F('A["`**bold**`"]')], ["a shape by @{}", F("A@{ shape: rect }")], ["a double circle", F("A(((x)))")], ["an ellipse", F("A(-x-)")], ["a trapezoid", F("A[/x\\]")],
  ["a shape left open", F("A[x --> B")], ["a quote left open", F('A["x] --> B')], ["an empty label", F('A[""]')], ["an unknown line", F("A-->B\naccTitle: x")], ["an unknown word after a node", F("A B")],
  ["the node end", F("end --> B")], ["a second loop at a node", F("A-->A\nA-->A")], ["an unknown front matter key", "---\nfoo: 1\n---\nflowchart TD\nA-->B"], ["front matter left open", "---\ntitle: x\nflowchart TD\nA-->B"],
  ["a control character", F("A[x\u0007]")], ["a direction override", F("A[x\u202e]")], ["a direction override as an entity", F("A[x#8238;]")],
];
for (const [what, source] of NOT) check(`null: ${what}`, parseMermaid(source) === null);

// Sequences.
const small = seq(S("participant U as User\nactor A as API\nU->>A: login\nA-->>U: token"));
check("participants with as, the default title", small?.title === "Sequence" && small.actors.map((a) => `${a.id}=${a.label}`).join() === "U=User,A=API" && messages(small) === "U>A:login:call A>U:token:return" && !small.marks);
for (const [arrow, kind] of [["->", "call"], ["-->", "return"], ["->>", "call"], ["-->>", "return"], ["-x", "fail"], ["--x", "fail"], ["-)", "async"], ["--)", "async"]]) {
  check(`arrow ${arrow}`, messages(seq(S(`a${arrow}b: x`))) === `a>b:x:${kind}` && messages(seq(S(`a ${arrow} b : x`))) === `a>b:x:${kind}`);
}
check("actors by first use, activation signs dropped", messages(seq(S("c->>+s: go\ns-->>-c: done"))) === "c>s:go:call s>c:done:return");
check("title, with and without a colon", seq(S("title Sign in\na->>b: x"))?.title === "Sign in" && seq(S("title: Sign in\na->>b: x"))?.title === "Sign in" && seq("---\ntitle: T\n---\nsequenceDiagram\na->>b: x")?.title === "T");
check("look is skipped", messages(seq(S("autonumber\n%% c\nactivate b\na->>b: x\ndeactivate b\nautonumber 10 5"))) === "a>b:x:call");
check("semicolons end statements, not entities", messages(seq(S('a->>b: one; b->>a: x#59;y &amp; #quot;q#quot;'))) === 'a>b:one:call b>a:x;y & "q":call');
check("what stands after a semicolon has to be a statement too", parseMermaid(S("a->>b: one; two")) === null);
check("names with spaces are renamed", messages(seq(S("Web App->>API-Gateway: x"))) === "n1>API-Gateway:x:call" && seq(S("Web App->>API-Gateway: x"))!.actors[0].label === "Web App");
check("a participant with a keyword's name can send", messages(seq(S("loop->>note: x"))) === "loop>note:x:call" && messages(seq(S("opt ->> par: x"))) === "opt>par:x:call");
const noted = seq(S("a->>b: 1\nNote over a,b: both<br/>sides\nNote right of b: r\nnote left of a: l\nb->>a: 2\nNote over a: end"));
check("notes", marks(noted) === "1|note|both sides|over|a|b ; 1|note|r|right|b ; 1|note|l|left|a ; 2|note|end|over|a");
const blocks = seq(S("loop Every second\nalt ok\na->>b: 1\nelse not ok\nb->>a: 2\nend\nend\nopt maybe\na->>b: 3\nend\npar x\na->>b: 4\nand y\na->>b: 5\nend\ncritical c\na->>b: 6\noption o\nbreak b\nend\nend"));
check("blocks, their parts and ends", marks(blocks) === "0|open|loop: Every second ; 0|open|alt: ok ; 1|part|else: not ok ; 2|close|end of alt ; 2|close|end of loop ; 2|open|opt: maybe ; 3|close|end of opt ; 3|open|par: x ; 4|part|and: y ; 5|close|end of par ; 5|open|critical: c ; 6|part|option: o ; 6|open|break: b ; 6|close|end of break ; 6|close|end of critical");
const deep = (n: number) => S("loop a\n".repeat(n) + "a->>b: x\n" + "end\n".repeat(n));
check("four blocks deep are drawn, five are not", seq(deep(4)) !== null && parseMermaid(deep(5)) === null);
const actorsOf = (n: number) => S(Array.from({ length: n }, (_, i) => `participant p${i}`).join("\n") + "\np0->>p1: x");
check("12 actors are drawn, 13 are not", seq(actorsOf(12))?.actors.length === 12 && parseMermaid(actorsOf(13)) === null);
check("40 messages are drawn, 41 are not", seq(S("a->>b: x\n".repeat(40))) !== null && parseMermaid(S("a->>b: x\n".repeat(41))) === null);
check("80 notes and block edges are drawn, 81 are not", seq(S("a->>b: x\n" + "Note over a: n\n".repeat(80))) !== null && parseMermaid(S("a->>b: x\n" + "Note over a: n\n".repeat(81))) === null);
check("a note of 61 characters is refused", parseMermaid(S(`a->>b: x\nNote over a: ${"n".repeat(61)}`)) === null);

const NOT_SEQ: [string, string][] = [
  ["box", "box Green\nparticipant a\nend\na->>b: x"], ["create", "a->>b: x\ncreate participant c\na->>c: y"], ["destroy", "a->>b: x\ndestroy b"], ["link", "a->>b: x\nlink a: D @ https://example.org"],
  ["links", 'a->>b: x\nlinks a: {"D": "u"}'], ["rect", "rect rgb(0,0,0)\na->>b: x\nend"], ["a two-way arrow", "a<<->>b: x"], ["a dotted two-way arrow", "a<<-->>b: x"], ["a half arrow", "a-|\\b: x"],
  ["a central connection", "a->>()b: x"], ["a message without text", "a->>b:"], ["a message without a colon", "a->>b"], ["an unknown line", "a->>b: x\nhello"], ["a block left open", "loop x\na->>b: y"],
  ["an end too many", "a->>b: x\nend"], ["else outside alt", "loop x\nelse y\na->>b: z\nend"], ["and outside par", "a->>b: x\nand y"], ["a note over three", "a->>b: x\nNote over a,b,c: n"],
  ["a note without text", "a->>b: x\nNote over a:"], ["two names for one actor", "participant a as One\nparticipant a as Two\na->>a: x"], ["one actor only", "a->>a: x"], ["no message", "participant a\nparticipant b"],
  ["a participant by @{}", 'participant a@{ "type": "database" }\na->>b: x'],
];
for (const [what, body] of NOT_SEQ) check(`null: ${what}`, parseMermaid(S(body)) === null);

check("parseDiagram never sets marks", !("marks" in (parseDiagram({ version: 1, title: "t", evidence: "measured", type: "sequence", actors: [{ id: "a", label: "a" }, { id: "b", label: "b" }], messages: [{ from: "a", to: "b", label: "x", kind: "call" }], marks: [{ before: 0, kind: "note", text: "n" }] }) as object)));

// The rows of notes and blocks: nothing covers anything, at the limits too.
const long = "w".repeat(60);
const limit = S(
  Array.from({ length: 12 }, (_, i) => `participant p${i} as ${long}`).join("\n") +
    `\nloop ${long}\nalt ${long}\nopt ${long}\npar ${long}\n` +
    Array.from({ length: 40 }, (_, i) => `p${i % 12}->>p${(i * 5) % 12}: ${long}\nNote ${["left of p0", "right of p11", "over p0,p11", "over p3"][i % 4]}: ${long}`).join("\n") +
    "\nend\nend\nend\nend",
);
const two = S(`Note left of a: ${long}\nNote over a: ${long}\nNote over a,b: ${long}\na->>a: self\nNote right of b: ${long}\nalt ${long}\nb->>a: x\nelse ${long}\nend`);
for (const [what, source] of [["the limits", limit], ["two actors", two]]) {
  const d = seq(source)!;
  for (const width of [300, 700, 1280]) {
    const l = layoutSequence(d, width);
    const rows = [...l.rows.map((r) => [r.top, r.bottom]), ...l.marks.map((m) => [m.y, m.y + m.h])].sort((a, b) => a[0] - b[0]);
    check(`${what} at ${width}: every message, note and block edge has a row of its own`, l.marks.length === d.marks!.length && rows.every((r, i) => i === 0 || r[0] >= rows[i - 1][1]) && rows[rows.length - 1][1] <= l.height);
    check(`${what} at ${width}: notes and bands are inside the picture, their text inside them`, l.marks.every((m) => m.x >= 0 && m.x + m.w <= l.width && m.lines.length >= 1 && m.lines.every((t) => widthOf(t) + 7 <= m.w)));
    check(`${what} at ${width}: actors and lifelines move with the notes`, l.actors.every((a) => a.x >= 0 && a.x + a.w <= l.width));
  }
}
const said = describeSequence(noted!);
check("the description names notes and blocks in their place", said.startsWith("1. a to b: 1\nNote over a and b: both sides\nNote right of b: r\nNote left of a: l\n2. b to a: 2") && describeSequence(blocks!).startsWith("[loop: Every second]\n[alt: ok]\n1."));

// Mutations of valid sources: never a throw, never a hang.
const seeds = [F("subgraph g [G]\nA([a]) -->|x| B{b} -.-> C[(c)]\nend\nC == t ==> D & E"), limit.slice(0, 1500) + "\nend\nend\nend\nend", S("alt x\nAlice->>+Bob: hi\nNote over Alice,Bob: n\nelse y\nBob--xAlice: no\nend"), chainOf(20)];
const bits = ["-", "=", ".", ">", "<", "x", "o", "|", '"', "[", "]", "(", ")", "{", "}", ";", ":", "&", "#", "%", "\n", " ", "end", "subgraph", "loop ", "<br>", "---", "é", "`", "@"];
let state = 12345;
const random = (n: number) => {
  state = (state * 1103515245 + 12345) % 2147483648;
  return Math.floor((state / 2147483648) * n);
};
const from = Date.now();
let threw = 0;
for (let i = 0; i < 300; i++) {
  let s = seeds[i % seeds.length];
  for (let k = 1 + random(6); k > 0; k--) {
    const at = random(s.length);
    const what = random(3);
    s = s.slice(0, at) + (what === 0 ? "" : bits[random(bits.length)]) + s.slice(at + (what === 1 ? 0 : 1 + random(4)));
  }
  try {
    parseMermaid(s);
  } catch {
    threw++;
  }
}
// Long runs that a careless pattern takes quadratic or worse time over.
for (const run of ["-", "=", ".", " ", "[", "(", "a", "&", "#1", "<br", "-.", " as", "x-"]) {
  const long = run.repeat(Math.floor(19_800 / run.length));
  for (const s of [F(`A -- ${long}`), F(`A -. ${long}`), F(`A == ${long}`), F(`A[${long}`), F(long), F(`subgraph a ${long} [`), S(`participant ${long}`), S(`a->>b: ${long}`), S(long), `---\n${long}`]) {
    try {
      parseMermaid(s);
    } catch {
      threw++;
    }
  }
}
const took = Date.now() - from;
check("300 mutated sources and long runs never throw", threw === 0);
check("and the whole run takes under 5 s", took < 5000);
console.log(`INFO mutations and long runs: ${took} ms`);

const drawn = REALISTIC.filter(([, source]) => parseMermaid(source) !== null).map(([name]) => name);
console.log(`INFO realistic fences drawn: ${drawn.length} of ${REALISTIC.length}; not drawn: ${REALISTIC.filter(([n]) => !drawn.includes(n)).map(([n]) => n).join(", ") || "none"}`);
check("at least 10 of the 12 realistic fences draw", REALISTIC.length === 12 && drawn.length >= 10);

if (failed) console.log(`INFO ${failed} of ${count} failed`);
