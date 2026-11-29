// Following the end of the conversation while the owner is there (ui-performance.md section 3.5). The scroll handler is passive and read once per
// frame; growth scrolls to the end only while the end is within STICK_PX, or when the owner has just sent a message.
import { useCallback, useEffect, useRef } from "react";

export const STICK_PX = 80;

/** `ref` goes on the scrolling element. `follow(force)` after the content grew: it scrolls to the end when stuck (or `force`). */
export function useStick<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const stuck = useRef(true);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let frame = 0;
    const read = () => {
      frame = 0;
      stuck.current = el.scrollHeight - el.scrollTop - el.clientHeight <= STICK_PX;
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(read);
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    // The area changes size (the window, the composer growing): the end stays the end for an owner who is at it.
    const resized = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => {
      if (stuck.current) el.scrollTop = el.scrollHeight;
    });
    resized?.observe(el);
    return () => {
      resized?.disconnect();
      el.removeEventListener("scroll", onScroll);
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);
  const follow = useCallback((force = false) => {
    const el = ref.current;
    if (!el) return;
    if (force) stuck.current = true;
    if (stuck.current) el.scrollTop = el.scrollHeight;
  }, []);
  return { ref, follow };
}
