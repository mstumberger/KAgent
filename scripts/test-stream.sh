#!/usr/bin/env bash
# The streamed pieces of an answer (ui-performance.md section 3.2): applied at most once per frame, none dropped or reordered, and
# complete at the end of a turn also where frames never come (a hidden tab). Runs web/src/stream.ts in node with a fake frame clock.
set -euo pipefail
cd "$(dirname "$0")/../web"
out=$(mktemp -d "$(pwd)/.stream-test.XXXXXX")
trap 'rm -rf "$out"' EXIT
cat > "$out/entry.ts" <<'TS'
import { appendReasoning, appendText, clearStream, clearText, flushStream, streamReasoning, streamText, subscribeStream } from "../src/stream";

let failed = 0;
const check = (name: string, ok: boolean) => { if (!ok) { failed++; console.log("FAIL " + name); } };
const g = globalThis as unknown as Record<string, unknown>;
let frames: (() => void)[] = [];
let nextId = 1;
g.requestAnimationFrame = (f: () => void) => { frames.push(f); return nextId++; };
g.cancelAnimationFrame = () => { frames = []; };
const runFrame = () => { const f = frames; frames = []; f.forEach((x) => x()); };

let heard = 0;
subscribeStream(() => { heard++; });

// Faster than frames: 500 pieces between two frames are one update, in order.
const pieces = Array.from({ length: 500 }, (_, i) => `[${i}]`);
pieces.forEach((p) => appendText("s", p));
check("nothing is applied before the frame", streamText("s") === "" && heard === 0);
runFrame();
check("one update for 500 pieces", heard === 1);
check("the text is the concatenation, in order", streamText("s") === pieces.join(""));
// Two sessions and the thinking in one frame.
appendText("a", "x"); appendText("b", "y"); appendReasoning("a", "think"); appendText("a", "z");
runFrame();
check("sessions and thinking are applied together", heard === 2 && streamText("a") === "xz" && streamText("b") === "y" && streamReasoning("a") === "think");

// A frame that never comes: the end of the turn applies what waits, then clears.
appendText("s", "tail");
check("a piece waits for its frame", streamText("s") === pieces.join(""));
flushStream();
check("flushStream applies it at once", streamText("s") === pieces.join("") + "tail");
appendText("s", "last");
clearText("s");
check("the end of an answer clears it after applying", streamText("s") === "" && heard >= 4);
appendText("s", "t"); appendReasoning("s", "r");
clearStream("s");
check("the end of a turn clears text and thinking", streamText("s") === "" && streamReasoning("s") === "");
const quiet = heard;
runFrame();
check("a frame after the flush finds nothing waiting", heard === quiet);

// No frames at all: the timer applies the pieces within 100 ms.
g.requestAnimationFrame = undefined;
const got = new Promise<string>((resolve) => { appendText("h", "one "); appendText("h", "two"); setTimeout(() => resolve(streamText("h")), 400); });
got.then((text) => {
  check("without frames the timer applies the pieces, complete", text === "one two");
  console.log(failed ? `STREAM FAILED: ${failed}` : "STREAM OK");
  process.exit(failed ? 1 : 0);
});
TS
./node_modules/.bin/vite build --ssr "$out/entry.ts" --outDir "$out/dist" --logLevel error
timeout 30 node "$out"/dist/entry.*js
