// The documents of a stored message (ocr.md section 12.8): one folded card each; the text is data and is shown as text, never as markdown.
import type { DocBlock } from "../documents";

export default function DocumentCards({ blocks }: { blocks: DocBlock[] }) {
  return (
    <div className="doc-cards">
      {blocks.map((b) => (
        <details key={b.n} className="doc-card" data-doc={b.n}>
          <summary>
            <span className="doc-card-name">{b.name}</span>
            <span className="doc-card-sum">{b.summary}</span>
          </summary>
          {b.body && <pre>{b.body}</pre>}
        </details>
      ))}
    </div>
  );
}
