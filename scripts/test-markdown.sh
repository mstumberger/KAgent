#!/usr/bin/env bash
# The markdown renderer must finish on ANY text, cut anywhere: an answer is rendered again on every streamed piece, so
# every prefix of it is an input. A row of a table cut before its closing pipe once made the renderer loop forever
# (the page hung and ran out of memory). Renders every prefix of sample answers; fails on a hang or a wrong shape.
set -euo pipefail
cd "$(dirname "$0")/../web"
out=$(mktemp -d "$(pwd)/.md-test.XXXXXX")
trap 'rm -rf "$out"' EXIT
cat > "$out/entry.tsx" <<'TSX'
import { renderToStaticMarkup } from "react-dom/server";
import Markdown from "../src/components/Markdown";
import { parseBlocks } from "../src/components/markdownParse";
import { cachedBlock, cacheSize, splitBlocks } from "../src/components/markdownBlocks";

const answer = [
  "## Recommended", "", "| Budget | GPU | VRAM |", "|--------|-----|------|", "| **Entry** | RTX 3060 | 12 GB |", "| Mid | `4070` | 16 GB |", "",
  "1. **One** - first", "", "2. **Two** - second", "", "- a", "- b", "", "> quote", "", "```rust", "let x = 1; | not a table", "```", "",
  "::widget{id=\"not an id\"}", "text | with a pipe", "| no closing pipe", "|", "||", "| a | b", "::widget{", "::x{", "#", "#####", ">", "-", "1.", "```",
].join("\n");
const hostile = ["|", "| a", "::widget{", "::a{b", "\n|\n|", "x\n| a | b\n|--", "| a |\n| - |", "|||||", "::", "::{", " | x", "\t| x"];

let failed = 0;
const check = (name: string, ok: boolean) => { if (!ok) { failed++; console.log("FAIL " + name); } };
const render = (text: string) => renderToStaticMarkup(<Markdown text={text} />);

const started = Date.now();
for (let n = 0; n <= answer.length; n++) render(answer.slice(0, n));
for (const h of hostile) render(h);
check("every prefix renders in time", Date.now() - started < 5000);

const full = render(answer);
check("a table with a header", /<table><thead><tr><th>Budget<\/th><th>GPU<\/th><th>VRAM<\/th><\/tr><\/thead>/.test(full));
check("cells take inline marks", full.includes("<td><strong>Entry</strong></td>") && full.includes("<td><code>4070</code></td>"));
check("the separator row is not shown", !full.includes("-----"));
check("numbered items keep their number across blank lines", full.includes('<ol start="2">'));
check("a pipe inside code is not a table", full.includes("let x = 1; | not a table"));
const cut = render("| Budget | GP");
check("a row cut mid-stream is a table row", cut.includes("<td>Budget</td><td>GP</td>"));
check("a directive cut mid-stream is text", render("::widget{").includes("::widget{"));
check("three dashes are a rule, not text", render("a\n\n---\n\nb") === '<div class="md"><p>a</p><hr/><p>b</p></div>');
check("a table without a separator has no header", !render("| a | b |\n| c | d |").includes("<th>"));

// Rendered in blocks (ui-performance.md section 3.3) is the same as rendered whole, for every prefix of every sample and of 3000 random texts.
const whole = (text: string) => renderToStaticMarkup(<div className="md">{parseBlocks(text)}</div>);
const bigger = answer + "\n\n" + ["```", "a", "", "", "b | c", "```", "", "> q1", "> q2", "", "> q3", "", "- x", "", "- y", "  - z", "", "   ", "\t", "text\r\nmore\r\n\r\nlast", "| a | b |", "|---|---|", "| 1 | 2 |", "", "| 3 | 4 |", "# H", "para", "---", "::widget{id=\"abc/1\"}", "x"].join("\n");
let equal = 0;
for (const sample of [answer, bigger, ...hostile]) {
  for (let n = 0; n <= sample.length; n++) {
    const prefix = sample.slice(0, n);
    if (render(prefix) !== whole(prefix)) { check("blocks equal whole for a prefix at " + n + " of " + JSON.stringify(sample.slice(0, 20)), false); break; }
    equal++;
  }
}
// The pieces that are closed do not change as the text grows: they are what is not parsed again.
const final = splitBlocks(bigger);
for (let n = 0; n <= bigger.length; n++) {
  const b = splitBlocks(bigger.slice(0, n));
  for (let j = 0; j < b.length - 1; j++) if (b[j] !== final[j]) { check("a closed block stays the same at " + n, false); n = bigger.length; break; }
}
// Random texts from the pieces that make blocks, cut anywhere.
const parts = ["```", "```rust", "", "", " ", "| a | b", "|---|", "- x", "1. y", "> q", "# h", "text", "::widget{", "---", "a | b", "\t", "**b** `c`"];
let seed = 7;
const rnd = (n: number) => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n; };
for (let k = 0; k < 3000; k++) {
  const lines: string[] = [];
  for (let l = rnd(12); l >= 0; l--) lines.push(parts[rnd(parts.length)]);
  let text = lines.join("\n");
  text = text.slice(0, rnd(text.length + 1));
  if (render(text) !== whole(text)) { check("random text " + JSON.stringify(text), false); break; }
  equal++;
}
check("blocks equal whole (" + equal + " texts)", equal > 3500);
// The cache is bounded and gives back what it parsed.
let parses = 0;
const parse = (t: string) => { parses++; return parseBlocks(t); };
for (let k = 0; k < 1000; k++) cachedBlock("block " + k, parse);
check("the cache holds at most 400 blocks", cacheSize() <= 400);
const before = parses;
cachedBlock("block 999", parse);
check("a block drawn again is not parsed again", parses === before);
cachedBlock("block 0", parse);
check("a block that fell out is parsed again", parses === before + 1);
cachedBlock("live block", parse, false);
check("a live block is not kept", cacheSize() <= 400 && (cachedBlock("live block", parse, false), parses === before + 3));
console.log(failed ? `MARKDOWN FAILED: ${failed}` : "MARKDOWN OK");
process.exit(failed ? 1 : 0);
TSX
./node_modules/.bin/vite build --ssr "$out/entry.tsx" --outDir "$out/dist" --logLevel error
timeout 30 node "$out"/dist/entry.*js
