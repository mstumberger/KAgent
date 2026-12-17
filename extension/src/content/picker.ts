// The block picker (docs/specs/extension.md section 8.5): boxes highlight under the mouse, a click takes the block, the arrow keys widen
// or narrow it, several blocks are collected, Escape leaves. Only the owner's own (trusted) events count: a page cannot click, press a key
// or press "Done" for him with a synthetic event. The page's click is stopped while the picker is on.

import { MAX_BLOCKS, type Block } from "../shared/types.ts";
import { toMarkdown } from "./markdown.ts";
import { createOverlay } from "./overlay.ts";

const MAX_BLOCK_TEXT = 50_000;

function blockOf(el: Element | null): Element | null {
  let cur = el;
  while (cur && cur !== document.body && cur !== document.documentElement) {
    const display = getComputedStyle(cur).display;
    if (!display.startsWith("inline") || display === "inline-block" || display === "inline-flex" || display === "inline-grid" || display === "inline-table") {
      if (!display.startsWith("table-") || display === "table-cell") break;
    }
    cur = cur.parentElement;
  }
  return cur && cur !== document.documentElement ? cur : document.body;
}

export function blockOfElement(el: Element): Block {
  const text = (el instanceof HTMLElement ? el.innerText : el.textContent ?? "").trim().slice(0, MAX_BLOCK_TEXT);
  return { tag: el.localName.toLowerCase().replace(/[^a-z0-9]/g, "").slice(0, 16) || "div", text, markdown: toMarkdown(el, { base: location.href }).slice(0, MAX_BLOCK_TEXT) };
}

export interface PickerEnd {
  done(blocks: Block[]): void;
  cancel(): void;
}

let active = false;

export function startPicker(end: PickerEnd): void {
  if (active) return;
  active = true;
  const o = createOverlay();
  const hover = document.createElement("div");
  hover.className = "box";
  hover.style.display = "none";
  o.root.appendChild(hover);
  const bar = document.createElement("div");
  bar.className = "bar";
  const label = document.createElement("span");
  const hint = document.createElement("span");
  hint.className = "hint";
  hint.textContent = "Click a block. Up/Down widen or narrow. Esc leaves.";
  const doneBtn = document.createElement("button");
  doneBtn.textContent = "Done";
  doneBtn.setAttribute("data-act", "done");
  const cancelBtn = document.createElement("button");
  cancelBtn.className = "quiet";
  cancelBtn.textContent = "Cancel";
  cancelBtn.setAttribute("data-act", "cancel");
  doneBtn.addEventListener("click", (e) => {
    if (e.isTrusted) finish(picked.map(blockOfElement));
  });
  cancelBtn.addEventListener("click", (e) => {
    if (e.isTrusted) finish(null);
  });
  bar.append(label, hint, doneBtn, cancelBtn);
  o.root.appendChild(bar);

  const picked: Element[] = [];
  const boxes: HTMLElement[] = [];
  let current: Element | null = null;
  const trail: Element[] = [];

  const place = (box: HTMLElement, el: Element): void => {
    const r = el.getBoundingClientRect();
    box.style.left = `${r.left}px`;
    box.style.top = `${r.top}px`;
    box.style.width = `${r.width}px`;
    box.style.height = `${r.height}px`;
  };
  const redraw = (): void => {
    label.textContent = `${picked.length} ${picked.length === 1 ? "block" : "blocks"}`;
    while (boxes.length > picked.length) boxes.pop()?.remove();
    picked.forEach((el, i) => {
      let b = boxes[i];
      if (!b) {
        b = document.createElement("div");
        b.className = "box picked";
        o.root.appendChild(b);
        boxes[i] = b;
      }
      place(b, el);
    });
    if (current) {
      hover.style.display = "block";
      place(hover, current);
    } else hover.style.display = "none";
  };

  const finish = (blocks: Block[] | null): void => {
    for (const [type, fn, cap] of listeners) window.removeEventListener(type, fn, cap);
    o.remove();
    active = false;
    if (blocks) end.done(blocks);
    else end.cancel();
  };

  const mine = (e: Event): boolean => e.target === o.host;
  const stop = (e: Event): void => {
    e.preventDefault();
    e.stopImmediatePropagation();
  };

  const onMove = (e: Event): void => {
    if (!e.isTrusted || mine(e)) return;
    const m = e as MouseEvent;
    const el = document.elementFromPoint(m.clientX, m.clientY);
    const next = blockOf(el);
    if (next !== current) {
      current = next;
      trail.length = 0;
      redraw();
    }
  };
  const onClick = (e: Event): void => {
    if (!e.isTrusted) return stop(e);
    // A click inside our own bar is handled by its buttons (the shadow root is closed: the window sees only the host).
    if (mine(e)) return;
    stop(e);
    if (!current) return;
    const at = picked.indexOf(current);
    if (at >= 0) picked.splice(at, 1);
    else if (picked.length < MAX_BLOCKS) picked.push(current);
    redraw();
  };
  const swallow = (e: Event): void => {
    if (!mine(e)) stop(e);
  };
  const onKey = (e: Event): void => {
    const k = e as KeyboardEvent;
    if (!k.isTrusted) return stop(e);
    if (k.key === "Escape") {
      stop(e);
      finish(null);
    } else if (k.key === "ArrowUp" && current) {
      stop(e);
      const parent = current.parentElement;
      if (parent && parent !== document.documentElement) {
        trail.push(current);
        current = parent;
        redraw();
      }
    } else if (k.key === "ArrowDown" && current) {
      stop(e);
      const child = trail.pop();
      if (child) {
        current = child;
        redraw();
      }
    } else if (k.key === "Enter" && picked.length) {
      stop(e);
      finish(picked.map(blockOfElement));
    }
  };
  const onScroll = (): void => redraw();

  const listeners: [string, EventListener, boolean][] = [
    ["mousemove", onMove, true],
    ["click", onClick, true],
    ["mousedown", swallow, true],
    ["mouseup", swallow, true],
    ["pointerdown", swallow, true],
    ["pointerup", swallow, true],
    ["auxclick", swallow, true],
    ["keydown", onKey, true],
    ["scroll", onScroll, true],
    ["resize", onScroll, true],
  ];
  for (const [type, fn, cap] of listeners) window.addEventListener(type, fn, cap);
  redraw();
}
