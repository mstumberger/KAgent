// "Open System -> Health check" from outside the page (the button of the weekly notice, `ui show` with view system and a section): the tab
// is handed over here, read when System mounts, or heard when it is already open.
let pending: string | null = null;

export const SYSTEM_TABS = ["overview", "health", "disk"] as const;
export type SystemTab = (typeof SYSTEM_TABS)[number];

const known = (t: string | null): t is SystemTab => t !== null && (SYSTEM_TABS as readonly string[]).includes(t);

export function openSystemTab(tab: string) {
  if (!known(tab)) return;
  pending = tab;
  window.dispatchEvent(new CustomEvent("kagent-system-tab", { detail: tab }));
}

export function takePendingTab(): SystemTab | null {
  const t = pending;
  pending = null;
  return known(t) ? t : null;
}
