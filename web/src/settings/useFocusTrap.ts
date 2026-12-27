// A dialog keeps the focus while it is open and gives it back when it closes (ui-settings.md section 4): Tab goes round inside, Escape
// closes. Dialogs can lie over each other; only the newest one acts.
import { useEffect, useRef, type RefObject } from "react";

const FOCUSABLE = "input:not([disabled]), button:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href]";

/** The open traps, oldest first. */
const stack: object[] = [];

/** `box` holds the dialog, `onClose` is called for Escape, `initial` names the control that gets the focus (else the first one). */
export function useFocusTrap(box: RefObject<HTMLElement | null>, onClose: () => void, initial?: RefObject<HTMLElement | null>) {
  // The latest `onClose`, so that the effect below starts once and not on every render.
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  }, [onClose]);

  useEffect(() => {
    const me = {};
    stack.push(me);
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    (initial?.current ?? box.current?.querySelector<HTMLElement>(FOCUSABLE))?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (stack[stack.length - 1] !== me) return;
      if (e.key === "Escape") {
        e.stopPropagation();
        close.current();
        return;
      }
      const el = box.current;
      if (e.key !== "Tab" || !el) return;
      const items = [...el.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((i) => i.offsetParent !== null);
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      const inside = el.contains(document.activeElement);
      if (e.shiftKey && (document.activeElement === first || !inside)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (document.activeElement === last || !inside)) {
        e.preventDefault();
        first.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      stack.splice(stack.indexOf(me), 1);
      before?.focus();
    };
  }, [box, initial]);
}
