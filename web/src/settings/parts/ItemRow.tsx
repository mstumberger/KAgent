// One item of a list on ONE line (ui-settings.md section 4): only the name gives way (cut with "...", the
// whole of it in its tooltip); the handle, the switch, the badges and the actions never shrink or wrap.
import type { ReactNode } from "react";
import Icon from "../../components/Icon";
import { Toggle } from "../ui";
import type { useDragList } from "../dragList";
import "./parts.css";

export interface ItemRowProps {
  name: string;
  /** The tooltip of the name; the name itself without one. */
  title?: string;
  /** With it the name is a button. */
  onOpen?: () => void;
  /** The row is reordered with `useDragList`: its list and the row's key. */
  grip?: { drag: ReturnType<typeof useDragList>; id: string };
  /** What stands before the name: a logo. */
  lead?: ReactNode;
  switch?: { checked: boolean; onChange: (checked: boolean) => void; label: string; disabled?: boolean };
  badges?: ReactNode;
  /** Secondary text; not shown in a list under 520 px. */
  info?: ReactNode;
  actions?: ReactNode;
  state?: ReactNode;
}

export default function ItemRow({ name, title, onOpen, grip, lead, switch: sw, badges, info, actions, state }: ItemRowProps) {
  return (
    <li {...(grip ? grip.drag.row(grip.id, "ui-item") : { className: "ui-item" })}>
      {grip && (
        <button {...grip.drag.handle(grip.id, name)}>
          <Icon name="handle" size={14} />
        </button>
      )}
      {sw && <Toggle checked={sw.checked} onChange={sw.onChange} disabled={sw.disabled} title={sw.label} />}
      {lead}
      {onOpen ? (
        <button type="button" className="ui-item-name" title={title ?? name} onClick={onOpen}>
          {name}
        </button>
      ) : (
        <span className="ui-item-name" title={title ?? name}>
          {name}
        </span>
      )}
      {badges && <span className="ui-item-part">{badges}</span>}
      <span className="ui-item-space" />
      {info && <span className="ui-item-part ui-item-info">{info}</span>}
      {state && <span className="ui-item-part ui-item-state">{state}</span>}
      {actions && <span className="ui-item-part ui-item-actions">{actions}</span>}
    </li>
  );
}
