// Markdown in blocks (ui-performance.md section 3.3). The renderer ends every block it knows (paragraph, list, quote, table,
// heading, rule, directive) at a blank line, and a code fence is the one block a blank line does not end. So the text can be cut
// at every blank line outside a fence, each piece parsed on its own, and the result is the one of the whole text. While an answer
// streams, every piece but the last is the same text as one frame earlier: it is not parsed again.
import type { ReactNode } from "react";

/** The text as the renderer reads it: the blocks of lines between blank lines, a fence (open or closed) kept whole. A blank line is nothing: it is not in any block. */
export function splitBlocks(text: string): string[] {
  const out: string[] = [];
  let cur: string[] = [];
  let fence = false;
  for (const line of text.replace(/\r\n/g, "\n").split("\n")) {
    // The renderer opens and closes a fence at a line that starts with three backticks, nothing else consumes such a line.
    if (line.startsWith("```")) fence = !fence;
    if (!fence && !line.trim()) {
      if (cur.length) out.push(cur.join("\n"));
      cur = [];
    } else cur.push(line);
  }
  if (cur.length) out.push(cur.join("\n"));
  return out;
}

const MAX_ENTRIES = 400;
const MAX_CHARS = 2_000_000;
const cache = new Map<string, ReactNode[]>();
let chars = 0;

/** The parsed block of `text`, from the cache when it was parsed before (a conversation opened again, a message drawn again). Least recently used goes first, within 400 blocks and 2 MB of text. */
export function cachedBlock(text: string, parse: (t: string) => ReactNode[], keep = true): ReactNode[] {
  const hit = cache.get(text);
  if (hit) {
    cache.delete(text);
    cache.set(text, hit);
    return hit;
  }
  const parsed = parse(text);
  if (!keep) return parsed;
  cache.set(text, parsed);
  chars += text.length;
  for (const [key] of cache) {
    if (cache.size <= MAX_ENTRIES && chars <= MAX_CHARS) break;
    cache.delete(key);
    chars -= key.length;
  }
  return parsed;
}

/** For the tests: how many blocks the cache holds. */
export function cacheSize(): number {
  return cache.size;
}
