// The "..." button at the end of a model row and its menu (models.md section 7.4): Edit, Tags, Usage, Delete. The list holds which menu is open.
import { useRef } from "react";
import Icon from "../../../components/Icon";
import Menu, { type MenuItem } from "../../../components/Menu";

const ITEMS: MenuItem[] = [
  { id: "edit", label: "Edit", icon: "pencil" },
  { id: "tags", label: "Edit tags", icon: "list" },
  { id: "usage", label: "Usage", icon: "chart" },
  { id: "delete", label: "Delete", icon: "trash", danger: true, separated: true },
];

export default function RowMenu({
  name,
  busy,
  anchor,
  onOpen,
  onClose,
  onEdit,
  onTags,
  onUsage,
  onDelete,
}: {
  /** The model's id as the owner reads it. */
  name: string;
  busy: boolean;
  /** Where this row's menu is open, or null when it is closed. */
  anchor: DOMRect | null;
  onOpen: (anchor: DOMRect) => void;
  onClose: () => void;
  onEdit: () => void;
  onTags: () => void;
  onUsage: () => void;
  onDelete: () => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button
        ref={button}
        type="button"
        className="pv-mini pv-iconbtn"
        disabled={busy}
        title="Edit, tags, usage, delete"
        aria-label={`More for ${name}`}
        aria-haspopup="menu"
        aria-expanded={anchor !== null}
        onClick={(e) => (anchor ? onClose() : onOpen(e.currentTarget.getBoundingClientRect()))}
      >
        <Icon name="more" size={14} />
      </button>
      {anchor && (
        <Menu
          items={ITEMS}
          anchor={anchor}
          label={`Actions for ${name}`}
          onClose={(restore) => {
            onClose();
            if (restore) button.current?.focus();
          }}
          onPick={(id) => (id === "edit" ? onEdit() : id === "tags" ? onTags() : id === "usage" ? onUsage() : onDelete())}
        />
      )}
    </>
  );
}
