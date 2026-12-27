// A dialog over the page: a title, a body that scrolls, a footer. `Confirm` (ui.tsx) is
// the special case of a question; this is the general one, for a form or a list. Escape
// and a click on the backdrop close it, the focus stays inside while it is open, and it
// goes back to where it was.
import { useId, useRef, type ReactNode } from "react";
import "./dialog.css";
import { useOverlay } from "../router/overlays";
import { useFocusTrap } from "./useFocusTrap";
import { RowNamesContext } from "./rowNames";

interface Props {
  title: string;
  children: ReactNode;
  /** Buttons under the body. */
  footer?: ReactNode;
  /** Called for Escape, the backdrop and the Close button. The caller may wait for a running action. */
  onClose: () => void;
  wide?: boolean;
}

export default function Dialog({ title, children, footer, onClose, wide = false }: Props) {
  useOverlay(true, onClose);
  const titleId = useId();
  const panel = useRef<HTMLDivElement>(null);
  useFocusTrap(panel, onClose);

  return (
    <RowNamesContext value={{}}>
      <div
        className="ui-confirm-backdrop"
        onClick={(e) => {
          if (e.target === e.currentTarget) onClose();
        }}
      >
        <div ref={panel} className={`ui-dialog${wide ? " wide" : ""}`} role="dialog" aria-modal="true" aria-labelledby={titleId}>
          <div className="ui-dialog-head">
            <h3 id={titleId}>{title}</h3>
            <button type="button" onClick={onClose}>
              Close
            </button>
          </div>
          <div className="ui-dialog-body">{children}</div>
          {footer && <div className="ui-dialog-foot">{footer}</div>}
        </div>
      </div>
    </RowNamesContext>
  );
}
