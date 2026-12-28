// The "..." button at the end of a model's row and its menu (as `RowMenu` of the Models page). No items: no button.
import { useRef, useState } from "react";
import Icon from "../../components/Icon";
import Menu, { type MenuItem } from "../../components/Menu";

export default function MoreMenu({ name, items, onPick }: { name: string; items: MenuItem[]; onPick: (id: string) => void }) {
  const button = useRef<HTMLButtonElement>(null);
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  if (items.length === 0) return null;
  return (
    <>
      <button
        ref={button}
        type="button"
        className="pv-mini pv-iconbtn lm-more-button"
        aria-label={`More for ${name}`}
        aria-haspopup="menu"
        aria-expanded={anchor !== null}
        onClick={(e) => setAnchor(anchor ? null : e.currentTarget.getBoundingClientRect())}
      >
        <Icon name="more" size={14} />
      </button>
      {anchor && (
        <Menu
          items={items}
          anchor={anchor}
          label={`Actions for ${name}`}
          onClose={(restore) => {
            setAnchor(null);
            if (restore) button.current?.focus();
          }}
          onPick={onPick}
        />
      )}
    </>
  );
}
