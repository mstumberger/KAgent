// The detail of the context card (context.md section 3): the legend's rows, each part opening into its items and an item into
// its children, read from `?detail=1` while the card is open. View only.
import { useEffect, useRef, useState } from "react";
import { percentText, readContextDetail, tokenText, useContextEventCount } from "../contextUsage";
import type { ContextDetail, ContextItem, ContextMore, ContextPart, NotSent } from "../contextUsage";
import { groupName } from "../settings/groups";
import { Leavable, LeftOutBlock } from "./LeftOut";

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
  /** Go to a stored message. */
  jump: (index: number) => void;
}

function Chevron() {
  return <span className="cx-chev" aria-hidden="true" />;
}

function More({ more, level }: { more: ContextMore; level: number }) {
  return (
    <div className="cx-line cx-more" style={{ paddingLeft: level * 14 }}>
      <span className="cx-chev" />
      <span className="cx-iname">
        and {more.count} more, {tokenText(more.tokens)} tokens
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
  const index = opens ? undefined : item.index;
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
  const row = opens ? (
    <button type="button" className="cx-line cx-item" data-item={path} style={style} title={title} aria-expanded={open} onClick={() => tree.toggle(path)}>
      {inner}
    </button>
  ) : index !== undefined ? (
    <button
      type="button"
      className="cx-line cx-item cx-jump"
      data-item={path}
      style={style}
      title={`${title} - show the message`}
      onClick={(e) => {
        // Not a click that pins the card: the card closes.
        e.stopPropagation();
        tree.jump(index);
      }}
    >
      {inner}
    </button>
  ) : (
    <div className="cx-line cx-item" data-item={path} style={style} title={title}>
      {inner}
    </div>
  );
  return (
    <>
      <Leavable leave={item.leave} row={path} label={item.label} indent={level * 14}>
        {row}
      </Leavable>
      {open && <Items items={item.children ?? []} more={item.more} path={path} level={level + 1} tree={tree} />}
    </>
  );
}

/** The legend: one `li` per part; the part's items are in a sibling element after its row, never `li` of this list. */
export function PartList({ parts, tools, detail, whole, open, toggle, jump }: { parts: ContextPart[]; tools: number; detail: ContextDetail | null } & Tree) {
  const tree = { whole, open, toggle, jump };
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
            {shown && <Items items={p.id === "tools" ? group.items.map((it) => ({ ...it, label: groupName(it.id, it.label) })) : group.items} more={group.more} path={p.id} level={1} tree={tree} />}
          </li>
        );
      })}
    </ul>
  );
}

/** A row under the parts that is no part: the room that is left. */
export function RoomRow({ row, label, tokens, whole }: { row: string; label: string; tokens: number; whole: number }) {
  return (
    <div className="cx-line" data-row={row}>
      <span className="cx-chev" />
      <i className="cx-dot" aria-hidden="true" />
      <span className="cx-iname">{label}</span>
      <span className="cx-inum">{tokenText(tokens)}</span>
      <span className="cx-ipct">{percentText(tokens, whole)}</span>
    </div>
  );
}

/** What exists but was not sent: collapsed, drawn only when there is something in it; no share of the bar. */
export function NotSentBlock({ notSent, open, toggle }: { notSent: NotSent; open: boolean; toggle: () => void }) {
  const { tools, skillsByName, shortened, leftOut = [] } = notSent;
  if (tools.length === 0 && skillsByName.length === 0 && shortened.count === 0 && leftOut.length === 0) return null;
  return (
    <div data-not-sent>
      <button type="button" className="cx-line" aria-expanded={open} onClick={toggle}>
        <Chevron />
        <span className="cx-iname">Not sent now</span>
      </button>
      {open && (
        <div className="cx-unsent">
          {leftOut.length > 0 && <LeftOutBlock entries={leftOut} />}
          {tools.length > 0 && (
            <section data-unsent="tools">
              <div className="cx-note">Tools not declared</div>
              {tools.map((g) => (
                <div key={g.group} className="cx-line cx-item">
                  <span className="cx-iname">
                    {groupName(g.group)} ({g.count})
                  </span>
                  <span className="cx-note">{tokenText(g.chars)} characters</span>
                </div>
              ))}
            </section>
          )}
          {skillsByName.length > 0 && (
            <section data-unsent="skills">
              <div className="cx-note">Skills listed by name only</div>
              <div className="cx-names">{skillsByName.join(", ")}</div>
            </section>
          )}
          {shortened.count > 0 && (
            <section data-unsent="shortened">
              <div className="cx-note">Old results shortened</div>
              <div className="cx-names">
                {shortened.count} {shortened.count === 1 ? "result" : "results"}, {tokenText(shortened.chars)} characters left out
              </div>
            </section>
          )}
        </div>
      )}
    </div>
  );
}
