// The menu as a tree (ui-settings.md section 22): the registry's pages in their groups, the sub-pages
// under their parent. A parent is not a page: it has no address, a click on it opens its first page.
import { SECTIONS, type Section, type SectionGroup } from "./registry";

export interface Parent {
  id: string;
  title: string;
  group: SectionGroup;
  /** Icon of the menu item (components/Icon.tsx). */
  icon: string;
}

export const PARENTS: Parent[] = [
  { id: "general", title: "General", group: "General", icon: "sliders" },
  { id: "desktop", title: "Desktop", group: "General", icon: "monitor" },
  { id: "about", title: "About", group: "General", icon: "info" },
  { id: "models", title: "Models", group: "Models and voice", icon: "box" },
  { id: "voice", title: "Voice", group: "Models and voice", icon: "mic" },
  { id: "tools", title: "Tools and permissions", group: "Agent", icon: "shield" },
  { id: "coders", title: "Coding agents", group: "Agent", icon: "terminal" },
  { id: "workflows", title: "Workflows", group: "Agent", icon: "list" },
  { id: "projects", title: "Projects", group: "Work", icon: "folder" },
  { id: "calendar", title: "Calendar", group: "Work", icon: "calendar" },
  { id: "telegram", title: "Telegram", group: "Connections", icon: "talk" },
  { id: "time-tracker", title: "Time tracker", group: "Work", icon: "calendar" },
  { id: "markets", title: "Markets", group: "Watching", icon: "bell" },
  { id: "remote-access", title: "Remote access", group: "Connections", icon: "shield" },
];

export type Entry = { parent: null; page: Section } | { parent: Parent; pages: Section[] };

export const parentOf = (section: Section): Parent | undefined => PARENTS.find((p) => p.id === section.parent);

/** "Models / Providers" for a sub-page, else the title. */
export function fullName(section: Section): string {
  const parent = parentOf(section);
  return parent ? `${parent.title} / ${section.title}` : section.title;
}

/** The entries of a group, in the registry's order; a parent stands where its first page does. */
export function entriesOf(group: SectionGroup): Entry[] {
  const entries: Entry[] = [];
  for (const page of SECTIONS.filter((x) => x.group === group)) {
    const parent = parentOf(page);
    if (!parent) entries.push({ parent: null, page });
    else if (!entries.some((e) => e.parent === parent)) entries.push({ parent, pages: SECTIONS.filter((x) => x.parent === parent.id) });
  }
  return entries;
}
