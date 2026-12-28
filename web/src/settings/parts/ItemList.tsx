// A named list of one-line rows (ui-settings.md section 4). The rows are `ItemRow`s.
import { Children, type ReactNode } from "react";
import "./parts.css";

export default function ItemList({ label, children, empty }: { label: string; children: ReactNode; empty?: ReactNode }) {
  return Children.toArray(children).length === 0 ? (
    <p className="hint ui-items-empty">{empty}</p>
  ) : (
    <ul className="ui-items" aria-label={label}>
      {children}
    </ul>
  );
}
