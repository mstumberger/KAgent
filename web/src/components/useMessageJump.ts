// `kagent-jump-message` (ui-performance.md section 4): the conversation scrolls to a stored message and marks it for about two
// seconds. Every message stands in an element with `data-i`, its stored index: the slot of the windowed list, else a wrapper.
import { useEffect, type RefObject } from "react";

export const MARK_MS = 2000;

export function useMessageJump(list: RefObject<HTMLElement | null>, windowed: boolean, jumpTo: (index: number) => void) {
  useEffect(() => {
    let frame = 0;
    let timer = 0;
    let marked: Element | null = null;
    const clear = () => {
      cancelAnimationFrame(frame);
      window.clearTimeout(timer);
      marked?.classList.remove("msg-mark");
      marked = null;
    };
    // A message that draws nothing (a step that only calls tools) stands for the next one that does.
    const find = (index: number) => {
      let el = list.current?.querySelector(`[data-i="${index}"]`) ?? null;
      while (el && !el.firstElementChild) el = el.nextElementSibling;
      return el;
    };
    const onJump = (e: Event) => {
      clear();
      const index = Number((e as CustomEvent).detail);
      if (windowed) jumpTo(index);
      let tries = 30;
      // The windowed list aligns the item for a few frames after it is drawn.
      let settle = windowed ? 6 : 0;
      const mark = () => {
        const el = find(index);
        if ((!el || settle-- > 0) && tries-- > 0) {
          frame = requestAnimationFrame(mark);
          return;
        }
        if (!el) return;
        if (!windowed) el.firstElementChild?.scrollIntoView({ block: "start" });
        marked = el;
        el.classList.add("msg-mark");
        timer = window.setTimeout(clear, MARK_MS);
      };
      frame = requestAnimationFrame(mark);
    };
    window.addEventListener("kagent-jump-message", onJump);
    return () => {
      window.removeEventListener("kagent-jump-message", onJump);
      clear();
    };
  }, [list, windowed, jumpTo]);
}
