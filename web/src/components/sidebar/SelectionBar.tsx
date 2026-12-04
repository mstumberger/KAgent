// The toolbar above the list while rows are selected (shell.md section 5.1): the count, Move, Archive, Delete and Clear.
import { useRef, useState, type KeyboardEvent } from "react";
import { useStore } from "../../store";
import Icon from "../Icon";
import Menu, { type MenuItem } from "../Menu";
import { archiveSelected, deleteSelected, moveSelected } from "./bulk";
import { clear, useSelection } from "./selection";
import { knownProjects } from "./sections";
import { refreshProjects } from "./store";

const NONE = "__none";

export default function SelectionBar() {
  const s = useStore();
  const { ids } = useSelection();
  const move = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState<{
    left: number;
    top: number;
    right: number;
    bottom: number;
  } | null>(null);
  if (ids.length === 0) return null;
  const rows = s.sessions.filter((x) => ids.includes(x.id));
  const allArchived = rows.length > 0 && rows.every((x) => x.archived);
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape" && !e.defaultPrevented) {
      e.preventDefault();
      e.stopPropagation();
      clear();
    }
  };
  return (
    <div className="sb-selbar" role="toolbar" aria-label="Selected conversations" onKeyDown={onKeyDown}>
      <div className="sb-selhead">
        <span className="sb-selcount" aria-live="polite">
          {ids.length} selected
        </span>
        <button type="button" className="sb-selclear" title="Clear the selection (Escape)" onClick={clear}>
          Clear
        </button>
      </div>
      <button
        ref={move}
        type="button"
        aria-haspopup="menu"
        aria-expanded={menu ? true : undefined}
        title="Move the selected conversations to a project"
        onClick={() => {
          if (menu) return setMenu(null);
          void refreshProjects();
          const r = move.current?.getBoundingClientRect();
          setMenu(r ? { left: r.left, top: r.top, right: r.right, bottom: r.bottom } : { left: 0, top: 0, right: 0, bottom: 0 });
        }}
      >
        <Icon name="folder" size={13} />
        Move
      </button>
      <button type="button" title={allArchived ? "Bring the selected conversations back" : "Put the selected conversations away"} onClick={() => void archiveSelected(!allArchived)}>
        <Icon name="box" size={13} />
        {allArchived ? "Unarchive" : "Archive"}
      </button>
      <button type="button" className="danger" title="Delete the selected conversations (with Undo)" onClick={() => deleteSelected()}>
        <Icon name="trash" size={13} />
        Delete
      </button>
      {menu && (
        <Menu
          items={[
            ...knownProjects(s.projects, s.sessions).map(([path, name]): MenuItem => ({
              id: path,
              label: name,
              icon: "folder",
            })),
            { id: NONE, label: "No project", icon: "close", separated: true },
          ]}
          anchor={menu}
          label="Move the selected conversations to a project"
          onClose={(restore) => {
            setMenu(null);
            if (restore) move.current?.focus();
          }}
          onPick={(id) => void moveSelected(id === NONE ? null : id)}
        />
      )}
    </div>
  );
}
