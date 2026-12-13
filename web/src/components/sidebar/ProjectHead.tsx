// The row of an added project in the Projects view (sidebar.md section 12.1): the name, the count of open sessions, a mark for a
// running agent or a question waiting, and on hover "New session here" and a menu (Tickets, Open in editor, Hide).
import { useRef, useState } from "react";
import { useStore } from "../../store";
import Icon from "../Icon";
import Menu, { type MenuItem } from "../Menu";
import type { Section } from "./sections";
import { createSession, hideProject, openInEditor, openTicketsFor, toggleFolder } from "./store";

type Anchor = { left: number; top: number; right: number; bottom: number };

const ITEMS: MenuItem[] = [
  { id: "tickets", label: "Tickets", icon: "list" },
  { id: "editor", label: "Open in editor", icon: "terminal" },
  { id: "hide", label: "Hide", icon: "eye", separated: true },
];

export default function ProjectHead({ section }: { section: Section }) {
  const s = useStore();
  const more = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<Anchor | null>(null);
  const path = section.path ?? "";
  const name = section.name ?? section.title;
  const ids = new Set(section.sessions.map((x) => x.id));
  const busy = section.sessions.some((x) => s.running.has(x.id) || !!x.agents);
  const asking = s.approvals.some((a) => ids.has(a.sessionId));
  const open = () => {
    const r = more.current?.getBoundingClientRect();
    setMenu(r ? { left: r.left, top: r.top, right: r.right, bottom: r.bottom } : { left: 0, top: 0, right: 0, bottom: 0 });
  };
  return (
    <div className="sb-head sb-project">
      <button type="button" className="sb-section" data-sb-nav title={path} aria-expanded={!section.closed} onClick={() => toggleFolder(path)}>
        <Icon name="folder" size={14} />
        <span className="sb-section-name">{section.title}</span>
        <span className="sb-section-count">({section.sessions.length})</span>
        {busy && <span className="sb-run" role="img" aria-label="running" />}
        {asking && (
          <span className="sb-ask" role="img" aria-label="waiting for you">
            ?
          </span>
        )}
        <span className={`sb-chevron${section.closed ? " closed" : ""}`}>
          <Icon name="chevron" size={12} />
        </span>
      </button>
      <button type="button" className="sb-add" aria-label="New session here" title="New session here" onClick={() => void createSession(path)}>
        <Icon name="plus" size={14} />
      </button>
      <button ref={more} type="button" className="sb-add sb-project-more" aria-label="Project menu" aria-haspopup="menu" aria-expanded={menu ? true : undefined} onClick={() => (menu ? setMenu(null) : open())}>
        <Icon name="more" size={14} />
      </button>
      {menu && (
        <Menu
          items={ITEMS}
          anchor={menu}
          label={`Actions for ${name}`}
          onClose={(restore) => {
            setMenu(null);
            if (restore) more.current?.focus();
          }}
          onPick={(id) => {
            if (id === "tickets") openTicketsFor(path);
            else if (id === "editor") void openInEditor(path);
            else if (id === "hide") void hideProject(name);
          }}
        />
      )}
    </div>
  );
}
