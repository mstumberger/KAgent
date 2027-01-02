// The tabs of the Flows view (docs/specs/flow-canvas.md section 2): what is open, in which order, and which is active ("" is the Map).
// Pure, except the read and write of `localStorage`.
export interface Tabs { open: string[]; active: string }

export const KEY = "kagent.flows.tabs";
/** A workflow's name (workflows.md section 2). */
const NAME = /^[a-z0-9][a-z0-9-]{0,63}$/;
export const MAP_ID = ".map";

export function parseTabs(raw: string | null): Tabs {
  try {
    const v = JSON.parse(raw ?? "null") as { open?: unknown; active?: unknown } | null;
    const list = Array.isArray(v?.open) ? v.open : [];
    const open = [...new Set(list.filter((n): n is string => typeof n === "string" && NAME.test(n)))];
    const active = typeof v?.active === "string" && open.includes(v.active) ? v.active : "";
    return { open, active };
  } catch {
    return { open: [], active: "" };
  }
}

export function loadTabs(): Tabs {
  try {
    return parseTabs(localStorage.getItem(KEY));
  } catch {
    return { open: [], active: "" };
  }
}

export function saveTabs(t: Tabs) {
  try {
    localStorage.setItem(KEY, JSON.stringify(t));
  } catch {
    // no storage: the tabs then last as long as the view
  }
}

/** The address part of a tab, and the tab of an address part (`null`: none named). */
export const idOfTab = (name: string) => name || MAP_ID;
export const tabOfId = (id: string | null) => (id === null ? null : id === MAP_ID ? "" : id);

/** The tab to show after `name` is closed: its left neighbour, the Map when it was the first. */
export function closeTab(open: string[], name: string): { open: string[]; next: string } {
  const at = open.indexOf(name);
  return { open: open.filter((n) => n !== name), next: at > 0 ? open[at - 1] : "" };
}

/** `open` with `name` moved to where `onto` stands. */
export function moveTab(open: string[], name: string, onto: string): string[] {
  const from = open.indexOf(name);
  const to = open.indexOf(onto);
  if (from < 0 || to < 0 || from === to) return open;
  const out = open.filter((n) => n !== name);
  out.splice(to, 0, name);
  return out;
}
