// A long conversation shows only what is near the screen (ui-performance.md section 4): no dependency. The height of each item is measured
// (ResizeObserver on the items that are drawn), an item not measured yet counts as ESTIMATE, two spacers stand for the items not drawn,
// and the items from OVERSCAN above the screen to OVERSCAN below it are drawn. Scrolling and resizing are read once per frame.
import { useCallback, useEffect, useLayoutEffect, useState, type RefObject } from "react";
import { STICK_PX } from "./useStick";

/** A conversation of this many messages or fewer is drawn whole, as it always was. */
export const WINDOW_AFTER = 80;
export const OVERSCAN = 1500;
/** The space under every item (the page's gap between messages): in the height of an item. */
export const SLOT_GAP = 16;
const ESTIMATE = 160;

interface View {
  top: number;
  h: number;
  pinned: boolean;
}

/** The first and last item that must stay drawn: the one with the focus, the ones the selection starts and ends in. */
interface Hold {
  lo: number;
  hi: number;
}

/** What the hook keeps between renders. An object of its own, changed in place: a ref is not read while a component renders. */
interface Mutable {
  heights: number[];
  view: View;
  hold: Hold | null;
  latched: boolean;
  lastKey: string | null;
  offsets: number[];
  rendered: [number, number];
  dirty: boolean;
}

export interface Windowed {
  /** False: draw everything, no wrapper. */
  active: boolean;
  start: number;
  end: number;
  before: number;
  after: number;
  slotRef: (el: HTMLElement | null) => void | (() => void);
  /** Scroll to item `index`: the window moves there first, then the item is aligned once it is drawn and measured. */
  jumpTo: (index: number) => void;
}

/** The range of items to draw: the offsets of the items, the view, what must be kept. */
export function rangeFor(offs: number[], view: View, hold: Hold | null): [number, number] {
  const count = offs.length - 1;
  const total = offs[count];
  const vh = view.h || 800;
  const top = view.pinned ? Math.max(0, total - vh) : view.top;
  let start = 0;
  while (start < count && offs[start + 1] < top - OVERSCAN) start++;
  let end = start;
  while (end < count && offs[end] < top + vh + OVERSCAN) end++;
  if (hold) {
    start = Math.min(start, hold.lo);
    end = Math.max(end, Math.min(count, hold.hi + 1));
  }
  return [start, end];
}

const indexOf = (node: Node | null, root: HTMLElement): number | null => {
  const slot = (node instanceof Element ? node : node?.parentElement)?.closest<HTMLElement>(".msg-slot");
  return slot && root.contains(slot) ? Number(slot.dataset.i) : null;
};

/** `ref` is the scrolling element; `onMeasured` runs after the items were measured and drawn again (the end follows there when it is followed). */
export function useWindow<T extends HTMLElement>(ref: RefObject<T | null>, count: number, resetKey: string | null, onMeasured: () => void): Windowed {
  const [m] = useState<Mutable>(() => ({ heights: [], view: { top: 0, h: 0, pinned: true }, hold: null, latched: false, lastKey: resetKey, offsets: [0], rendered: [0, 0], dirty: false }));
  const [, setVersion] = useState(0);
  const bump = useCallback(() => setVersion((v) => v + 1), []);
  if (m.lastKey !== resetKey) {
    m.lastKey = resetKey;
    m.heights = [];
    m.latched = false;
    m.hold = null;
    m.view = { ...m.view, top: 0, pinned: true };
  }
  if (count > WINDOW_AFTER) m.latched = true;
  const active = m.latched;

  const offs: number[] = new Array(count + 1);
  offs[0] = 0;
  for (let i = 0; i < count; i++) offs[i + 1] = offs[i] + (m.heights[i] || ESTIMATE);
  m.offsets = offs;
  const [start, end] = active ? rangeFor(offs, m.view, m.hold) : [0, count];
  m.rendered = [start, end];

  // The size of every item that is drawn. A change above the screen moves the scroll position by the same amount (the browser's own anchoring is off).
  const [observer] = useState(() =>
    typeof ResizeObserver === "undefined"
      ? null
      : new ResizeObserver((entries) => {
          const el = ref.current;
          if (!el) return;
          let above = 0;
          let changed = false;
          for (const e of entries) {
            const target = e.target as HTMLElement;
            const i = Number(target.dataset.i);
            const size = Math.round(e.borderBoxSize?.[0]?.blockSize ?? target.offsetHeight) + SLOT_GAP;
            const old = m.heights[i] ?? 0;
            if (Math.abs(size - old) < 1) continue;
            changed = true;
            if (!m.view.pinned && m.offsets[i + 1] <= m.view.top) above += size - (old || ESTIMATE);
            m.heights[i] = size;
          }
          if (!changed) return;
          if (above) {
            el.scrollTop += above;
            m.view = { ...m.view, top: m.view.top + above };
          }
          m.dirty = true;
          bump();
        }),
  );
  const slotRef = useCallback(
    (el: HTMLElement | null) => {
      if (!el || !observer) return;
      observer.observe(el);
      return () => observer.unobserve(el);
    },
    [observer],
  );

  // The scroll position, the size of the area, the focus and the selection: read once per frame, drawn again only when the range moved.
  useEffect(() => {
    const el = ref.current;
    if (!el || !active) return;
    let frame = 0;
    const read = () => {
      frame = 0;
      const top = el.scrollTop;
      const h = el.clientHeight;
      m.view = { top, h, pinned: el.scrollHeight - top - h <= STICK_PX };
      const found: number[] = [];
      const focus = indexOf(document.activeElement, el);
      if (focus !== null) found.push(focus);
      const sel = document.getSelection();
      if (sel && !sel.isCollapsed) {
        for (const node of [sel.anchorNode, sel.focusNode]) {
          const i = indexOf(node, el);
          if (i !== null) found.push(i);
        }
      }
      m.hold = found.length ? { lo: Math.min(...found), hi: Math.max(...found) } : null;
      const [s, e] = rangeFor(m.offsets, m.view, m.hold);
      if (s !== m.rendered[0] || e !== m.rendered[1]) bump();
    };
    const ask = () => {
      if (!frame) frame = requestAnimationFrame(read);
    };
    ask();
    el.addEventListener("scroll", ask, { passive: true });
    el.addEventListener("focusin", ask);
    window.addEventListener("resize", ask, { passive: true });
    document.addEventListener("selectionchange", ask);
    return () => {
      el.removeEventListener("scroll", ask);
      el.removeEventListener("focusin", ask);
      window.removeEventListener("resize", ask);
      document.removeEventListener("selectionchange", ask);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [ref, active, bump]);

  useLayoutEffect(() => {
    if (!m.dirty) return;
    m.dirty = false;
    onMeasured();
  });

  const jumpTo = useCallback(
    (index: number) => {
      const el = ref.current;
      if (!el) return;
      m.view = { ...m.view, pinned: false };
      el.scrollTop = m.offsets[Math.max(0, Math.min(index, m.offsets.length - 2))];
      const align = (tries: number) => {
        el.querySelector<HTMLElement>(`.msg-slot[data-i="${index}"]`)?.scrollIntoView({ block: "start" });
        if (tries > 0) requestAnimationFrame(() => align(tries - 1));
      };
      requestAnimationFrame(() => align(4));
    },
    [ref],
  );

  return { active, start, end, before: offs[start], after: offs[count] - offs[end], slotRef, jumpTo };
}
