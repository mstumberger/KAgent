// Zoom and pan of a flow (diagrams.md section 9.4). The drawing is `size` times the scale inside a box that scrolls; dragging
// moves the box's scroll, and the wheel zooms at the pointer. The page itself is never zoomed.
import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type PointerEvent } from "react";

export const MIN_SCALE = 0.25;
export const MAX_SCALE = 3;
/** A picture wider than the box opens no smaller than this. */
const OPEN_MIN = 0.75;
const STEP = 1.25;
/** A pointer that moves less than this has clicked. */
const DRAG = 4;

const clamp = (s: number) => Math.min(MAX_SCALE, Math.max(MIN_SCALE, s));

/** A point of the drawing (in its own units) that has to stay at a point of the window. */
interface Anchor { x: number; y: number; clientX: number; clientY: number }

/** `start`: where the flow begins, from the left; a picture wider than the box opens there. `least`: the smallest size it opens at. */
export function useZoom(size: { width: number; height: number }, start: number, full: boolean, least = OPEN_MIN) {
  /** The box that scrolls. */
  const box = useRef<HTMLDivElement>(null);
  const [boxWidth, setBoxWidth] = useState(0);
  /** `null`: the opening size, which follows the box. */
  const [chosen, setChosen] = useState<number | null>(null);
  const opening = boxWidth > 0 ? Math.min(1, Math.max(least, boxWidth / size.width)) : 1;
  const scale = chosen ?? opening;
  const anchor = useRef<Anchor | null>(null);
  const latest = useRef(scale);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => {
      if (el.clientWidth > 0) setBoxWidth(el.clientWidth);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => {
      observer.disconnect();
    };
  }, []);

  const opened = useRef(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (opened.current || !el || boxWidth === 0) return;
    opened.current = true;
    el.scrollLeft = start * scale - el.clientWidth / 2;
  }, [boxWidth, scale, start]);

  useLayoutEffect(() => {
    latest.current = scale;
    const a = anchor.current;
    const el = box.current;
    const svg = el?.querySelector("svg");
    anchor.current = null;
    if (!a || !el || !svg) return;
    const r = svg.getBoundingClientRect();
    el.scrollLeft += r.left + a.x * scale - a.clientX;
    el.scrollTop += r.top + a.y * scale - a.clientY;
  }, [scale]);

  /** To `to`, keeping what is under the window point (the middle of the box without one) where it is. */
  const zoomTo = (to: number, clientX?: number, clientY?: number) => {
    const el = box.current;
    const svg = el?.querySelector("svg");
    const next = clamp(to);
    if (!el || !svg || next === latest.current) return;
    const b = el.getBoundingClientRect();
    const r = svg.getBoundingClientRect();
    const px = clientX ?? b.left + b.width / 2;
    const py = clientY ?? b.top + b.height / 2;
    const now = r.width / size.width;
    anchor.current = { x: (px - r.left) / now, y: (py - r.top) / now, clientX: px, clientY: py };
    latest.current = next;
    setChosen(next);
  };

  /** The whole picture in the box, never larger than its own size. */
  const fit = () => {
    const el = box.current;
    if (!el) return;
    // In an answer the box is as high as its drawing, up to the limit the style sets.
    const room = full ? el.clientHeight : parseFloat(getComputedStyle(el).maxHeight) || el.clientHeight;
    const to = clamp(Math.min(1, el.clientWidth / size.width, room / size.height));
    anchor.current = null;
    latest.current = to;
    setChosen(to);
    el.scrollLeft = 0;
    el.scrollTop = 0;
  };

  const zoom = useRef(zoomTo);
  useEffect(() => {
    zoom.current = zoomTo;
  });
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      // Without Ctrl the wheel scrolls the page in an answer.
      if (!e.ctrlKey && !full) return;
      e.preventDefault();
      e.stopPropagation();
      const by = e.deltaY * (e.deltaMode === 1 ? 16 : 1);
      zoom.current(latest.current * Math.exp(-Math.max(-120, Math.min(120, by)) * 0.002), e.clientX, e.clientY);
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => {
      el.removeEventListener("wheel", wheel);
    };
  }, [full]);

  const press = useRef<{ id: number; x: number; y: number; moved: boolean } | null>(null);
  const dragged = useRef(false);
  const pan = {
    onPointerDown: (e: PointerEvent) => {
      dragged.current = false;
      // A finger scrolls the box by itself.
      if (e.button === 0 && e.pointerType !== "touch") press.current = { id: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
    },
    onPointerMove: (e: PointerEvent) => {
      const p = press.current;
      const el = box.current;
      if (!p || !el || e.pointerId !== p.id) return;
      if (!(e.buttons & 1)) {
        press.current = null;
        return;
      }
      if (!p.moved && Math.hypot(e.clientX - p.x, e.clientY - p.y) < DRAG) return;
      if (!p.moved) el.setPointerCapture(p.id);
      p.moved = dragged.current = true;
      el.scrollLeft -= e.clientX - p.x;
      el.scrollTop -= e.clientY - p.y;
      p.x = e.clientX;
      p.y = e.clientY;
    },
    onPointerUp: () => {
      press.current = null;
    },
    onPointerCancel: () => {
      press.current = null;
    },
    /** A drag is not a click. */
    onClickCapture: (e: MouseEvent) => {
      if (dragged.current) e.stopPropagation();
      dragged.current = false;
    },
  };

  return { box, scale, pan, zoomIn: () => zoomTo(latest.current * STEP), zoomOut: () => zoomTo(latest.current / STEP), fit };
}
