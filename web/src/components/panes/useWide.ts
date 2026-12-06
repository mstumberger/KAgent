// Whether the window is wide enough for a column beside the conversation (sidebar.md "Resizable panes").
import { useSyncExternalStore } from "react";

/** The work column stands on the right from this width of the window. */
export const WORK_COLUMN_MIN = 1100;

const query = () => (typeof window.matchMedia === "function" ? window.matchMedia(`(min-width: ${WORK_COLUMN_MIN}px)`) : null);

function subscribe(notify: () => void) {
  const media = query();
  if (!media) return () => {};
  media.addEventListener("change", notify);
  return () => {
    media.removeEventListener("change", notify);
  };
}

export function useWide(): boolean {
  return useSyncExternalStore(subscribe, () => query()?.matches ?? false);
}
