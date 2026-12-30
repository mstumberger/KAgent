// The detail of the context card (context.md section 3): the legend's rows, each part opening into its items and an item into
// its children, read from `?detail=1` while the card is open. View only.
import { useEffect, useRef, useState } from "react";
import { percentText, readContextDetail, tokenText, useContextEventCount } from "../contextUsage";
import type { ContextDetail, ContextItem, ContextMore, ContextPart } from "../contextUsage";

/** Read the detail when the card opens, on each `contextUsage` event of the conversation and when `again` changes. */
export function useContextDetail(sessionId: string, again: number): ContextDetail | null {
  const [got, setGot] = useState<{ sessionId: string; detail: ContextDetail | null } | null>(null);
  const asked = useRef(0);
  const taken = useRef(0);
  const event = useContextEventCount(sessionId);
  useEffect(() => {
    const n = ++asked.current;
    void readContextDetail(sessionId).then((detail) => {
      // A failed read keeps what was shown; an answer older than the one shown is dropped.
      if (detail === undefined || n < taken.current) return;
      taken.current = n;
      setGot({ sessionId, detail });
    });
  }, [sessionId, event, again]);
  return got?.sessionId === sessionId ? got.detail : null;
}

interface Tree {
  whole: number;
  open: ReadonlySet<string>;
  toggle: (key: string) => void;
}

function Chevron() {
  return <span className="cx-chev" aria-hidden="true" />;
}

function More({ more, level }: { more: ContextMore; level: number }) {
  return (
    <div className="cx-line cx-more" style={{ paddingLeft: level * 14 }}>
      <span className="cx-chev" />
      <span className="cx-iname">
        and {more.count} more, {tokenText(more.tokens)}
      </span>
    </div>
  );
}

function Items({ items, more, path, level, tree }: { items: ContextItem[]; more?: ContextMore; path: string; level: number; tree: Tree }) {
  return (
    <div className="cx-items">
      {items.map((it) => (
        <Item key={it.id} item={it} path={`${path}/${it.id}`} level={level} tree={tree} />
      ))}
      {more && more.count > 0 && <More more={more} level={level} />}
    </div>
  );
}

function Item({ item, path, level, tree }: { item: ContextItem; path: string; level: number; tree: Tree }) {
  const opens = (item.children?.length ?? 0) > 0 || (item.more?.count ?? 0) > 0;
  const open = opens && tree.open.has(path);
  const title = `${item.label} - ${item.chars.toLocaleString()} characters`;
  const style = { paddingLeft: level * 14 };
  const inner = (
    <>
      {opens ? <Chevron /> : <span className="cx-chev" />}
      <span className="cx-iname">
        {item.label}
        {item.count !== undefined && ` (${item.count})`}
        {item.note && <span className="cx-note"> {item.note}</span>}
      </span>
      <span className="cx-inum">{tokenText(item.tokens)}</span>
      <span className="cx-ipct">{percentText(item.tokens, tree.whole)}</span>
    </>
  );
  return (
    <>
      {opens ? (
        <button type="button" className="cx-line cx-item" data-item={path} style={style} title={title} aria-expanded={open} onClick={() => tree.toggle(path)}>
          {inner}
        </button>
      ) : (
        <div className="cx-line cx-item" data-item={path} style={style} title={title}>
          {inner}
        </div>
      )}
      {open && <Items items={item.children ?? []} more={item.more} path={path} level={level + 1} tree={tree} />}
    </>
  );
}

/** The legend: one `li` per part; the part's items are in a sibling element after its row, never `li` of this list. */
export function PartList({ parts, tools, detail, whole, open, toggle }: { parts: ContextPart[]; tools: number; detail: ContextDetail | null } & Tree) {
  const tree = { whole, open, toggle };
  return (
    <ul className="cx-legend">
      {parts.map((p) => {
        const group = detail?.groups?.find((g) => g.part === p.id && g.items.length + (g.more?.count ?? 0) > 0);
        const shown = !!group && open.has(p.id);
        const title = `${p.chars.toLocaleString()} characters`;
        const inner = (
          <>
            {group ? <Chevron /> : <span className="cx-chev" />}
            <i className={`cx-dot cx-${p.id}`} aria-hidden="true" />
            <span className="cx-name">
              {p.label}
              {p.id === "tools" && tools > 0 ? ` (${tools})` : ""}
            </span>
            <span className="cx-num">{tokenText(p.tokens)}</span>
            <span className="cx-pct">{percentText(p.tokens, whole)}</span>
          </>
        );
        return (
          <li key={p.id} data-part={p.id}>
            {group ? (
              <button type="button" className="cx-line" title={title} aria-expanded={shown} onClick={() => toggle(p.id)}>
                {inner}
              </button>
            ) : (
              <div className="cx-line" title={title}>
                {inner}
              </div>
            )}
            {shown && <Items items={group.items} more={group.more} path={p.id} level={1} tree={tree} />}
          </li>
        );
      })}
    </ul>
  );
}
