// The keys of the settings menu (ui-settings.md section 22): Up, Down, Home and End move among the
// shown items (Up from the first goes back to `above`, the search field), Right unfolds a parent, Left folds it or goes from a sub-page to its parent. Tab is
// left alone.
import type { KeyboardEvent } from "react";

export function menuKeys(e: KeyboardEvent<HTMLElement>, fold: (parent: string, open: boolean) => void, above?: HTMLElement | null) {
  if (e.altKey || e.ctrlKey || e.metaKey) return;
  const items = [...e.currentTarget.querySelectorAll<HTMLButtonElement>("button")];
  const at = items.indexOf(e.target as HTMLButtonElement);
  if (at < 0) return;
  const here = items[at];
  const parent = here.dataset.parent;
  const open = here.getAttribute("aria-expanded") === "true";
  const moves: Record<string, number> = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: items.length - 1 };
  if (e.key === "ArrowUp" && at === 0) {
    above?.focus();
  } else if (e.key in moves) {
    items[moves[e.key]]?.focus();
  } else if (e.key === "ArrowRight" && parent && !open) {
    fold(parent, true);
  } else if (e.key === "ArrowLeft" && parent && open) {
    fold(parent, false);
  } else if (e.key === "ArrowLeft" && here.dataset.of) {
    items.find((b) => b.dataset.parent === here.dataset.of)?.focus();
  } else {
    return;
  }
  e.preventDefault();
}
