// The menu of the settings pages (ui-settings.md section 22): drawn in the sidebar while Settings is open,
// in place of the list. A tree: the pages of a parent are under it, and only the open page's parent is
// unfolded unless the owner unfolds another.
import { useLayoutEffect, useRef, useState } from "react";
import Icon from "../components/Icon";
import { setSection, useStore } from "../store";
import { GROUPS, currentSection, type Section } from "./registry";
import { entriesOf, type Parent } from "./tree";
import { menuKeys } from "./menuKeys";
import "./settings-shell.css";

export default function SettingsMenu() {
  const s = useStore();
  const section = currentSection(s.settingsSection);
  const nav = useRef<HTMLElement>(null);
  // What the owner folded or unfolded by hand; without an entry a parent is open while it holds the open page.
  const [byHand, setByHand] = useState<Record<string, boolean>>({});
  const isOpen = (id: string) => byHand[id] ?? section.parent === id;
  const fold = (id: string, open: boolean) => setByHand((h) => ({ ...h, [id]: open }));
  /** Back to the default: open while it holds the open page. */
  const release = (id: string) => setByHand((h) => Object.fromEntries(Object.entries(h).filter(([k]) => k !== id)));
  const currentOpen = section.parent ? isOpen(section.parent) : true;

  // A page opened from elsewhere (a link, the select) is shown, also under a parent folded before. Adjusted while
  // rendering, so no frame shows the folded state.
  const [shown, setShown] = useState(section.id);
  if (shown !== section.id) {
    setShown(section.id);
    if (section.parent && byHand[section.parent] === false) release(section.parent);
  }
  // The item of the open page is scrolled into view inside the menu only: `scrollIntoView` would move outer boxes too.
  useLayoutEffect(() => {
    const box = nav.current;
    const item = box?.querySelector("[aria-current]");
    if (!box || !item) return;
    const outer = box.getBoundingClientRect();
    const at = item.getBoundingClientRect();
    if (at.top < outer.top) box.scrollTop -= outer.top - at.top;
    else if (at.bottom > outer.bottom) box.scrollTop += at.bottom - outer.bottom;
  }, [section.id, currentOpen]);

  const item = (x: Section, under?: Parent) => (
    <button
      key={x.id}
      type="button"
      className={`settings-nav-item${x.id === section.id ? " active" : ""}`}
      aria-current={x.id === section.id ? "page" : undefined}
      title={x.keywords.join(", ")}
      data-of={under?.id}
      onClick={() => setSection(x.id)}
    >
      {!under && <Icon name={x.icon} size={15} />}
      <span>{x.title}</span>
    </button>
  );

  const branch = (parent: Parent, pages: Section[]) => {
    const open = isOpen(parent.id);
    const holds = section.parent === parent.id;
    return (
      <div className="settings-nav-branch" key={parent.id}>
        <button
          type="button"
          className={`settings-nav-parent${holds ? (open ? " holds" : " active") : ""}`}
          aria-expanded={open}
          aria-current={holds && !open ? "true" : undefined}
          data-parent={parent.id}
          onClick={() => {
            if (holds) fold(parent.id, !open);
            else {
              release(parent.id);
              setSection(pages[0].id);
            }
          }}
        >
          <Icon name={parent.icon} size={15} />
          <span>{parent.title}</span>
          <span className="settings-nav-chevron">
            <Icon name="chevron" size={13} />
          </span>
        </button>
        {open && (
          <div className="settings-nav-sub" role="group" aria-label={parent.title}>
            {pages.map((x) => item(x, parent))}
          </div>
        )}
      </div>
    );
  };

  return (
    <nav ref={nav} className="settings-nav" aria-label="Settings sections" onKeyDown={(e) => menuKeys(e, fold)}>
      {GROUPS.map((g) => (
        <div className="settings-nav-group" key={g}>
          <div className="settings-nav-heading">{g}</div>
          {entriesOf(g).map((e) => (e.parent ? branch(e.parent, e.pages) : item(e.page)))}
        </div>
      ))}
    </nav>
  );
}
