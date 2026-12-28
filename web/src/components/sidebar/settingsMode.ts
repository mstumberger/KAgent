// Settings take over the sidebar (ui-settings.md section 22): where Back goes, and Escape.
import { useEffect, useRef } from "react";
import { overlayCount } from "../../router/overlays";
import { getStore, setView, useStore } from "../../store";
import type { View } from "../../nav";

/** The last view that was not Settings; a window opened on Settings has none and goes back to the chat. */
let before: View = "chat";

export function noteView(view: View) {
  if (view !== "settings") before = view;
}

/** Back: the normal sidebar and the view the owner was on. */
export function leaveSettings() {
  if (getStore().view === "settings") setView(before);
}

/** Escape leaves Settings when nothing else wants it: no dialog, menu or list open, no field in use, the drawer shut. */
export function useSettingsEscape() {
  const s = useStore();
  const on = s.view === "settings" && !s.sidebarDrawer;
  const latest = useRef(on);
  useEffect(() => {
    latest.current = on;
  });
  useEffect(() => {
    noteView(s.view);
  }, [s.view]);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || !latest.current || overlayCount() > 0) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) return;
      if (document.querySelector(".dd-list, [role=dialog], [role=alertdialog], .menu")) return;
      leaveSettings();
    };
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("keydown", key);
    };
  }, []);
}
