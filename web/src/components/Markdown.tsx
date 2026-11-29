// The answer's text as blocks (ui-performance.md section 3.3); the parser is markdownParse.tsx.
import { memo } from "react";
import { countRender } from "../perfCount";
import { cachedBlock, splitBlocks } from "./markdownBlocks";
import { parseBlocks } from "./markdownParse";

/** One block of the text, parsed once for as long as its text is the same (and again from the cache when the conversation is opened again). */
const Block = memo(function Block({ text, keep }: { text: string; keep: boolean }) {
  countRender("MarkdownBlock");
  return <>{cachedBlock(text, parseBlocks, keep)}</>;
});

/** `live`: the answer is being written, so its last block changes every frame and is not kept in the cache. */
export default function Markdown({ text, live = false }: { text: string; live?: boolean }) {
  countRender("Markdown");
  const blocks = splitBlocks(text);
  return (
    <div className="md">
      {blocks.map((b, i) => (
        <Block key={i} text={b} keep={!(live && i === blocks.length - 1)} />
      ))}
    </div>
  );
}
