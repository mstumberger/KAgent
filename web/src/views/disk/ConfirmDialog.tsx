// The confirm of a removal: the count and the total, each item with how it goes, which can be undone (docs/specs/health.md section 7.5).
import { useEffect, useRef } from "react";
import { human } from "../health/api";
import type { CleanupItem } from "./cleanup";

export default function ConfirmDialog({ items, busy, onDo, onCancel }: { items: CleanupItem[]; busy: boolean; onDo: () => void; onCancel: () => void }) {
  const total = items.reduce((a, i) => a + i.bytes, 0);
  const trashed = items.filter((i) => i.how === "moved to the trash");
  const ref = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    ref.current?.focus();
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onCancel();
    };
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("keydown", key);
    };
  }, [onCancel]);
  return (
    <div className="cl-backdrop">
      <div className="cl-dialog card" role="dialog" aria-modal="true" aria-label="Confirm the removal">
        <h3 className="cl-title">Remove {items.length} {items.length === 1 ? "item" : "items"} ({human(total)})?</h3>
        <ul className="cl-confirm-list">
          {items.map((i) => (
            <li key={i.id} data-id={i.id}>
              <b>{i.title}</b> <span className="hint">{human(i.bytes)}</span>
              <div><code>{i.how}</code></div>
              {i.warning && <div className="hint">{i.warning}</div>}
            </li>
          ))}
        </ul>
        <p className="cl-undo">
          {trashed.length > 0 ? `${trashed.length} go to the trash and can be undone from Changes. ` : ""}
          {items.length - trashed.length > 0 ? `${items.length - trashed.length} are removed by a command and cannot be undone. ` : ""}
          Nothing else is touched.
        </p>
        <div className="cl-buttons">
          <button className="cl-do danger" disabled={busy} onClick={onDo}>{busy ? "Removing..." : "Remove"}</button>
          <button ref={ref} className="cl-cancel-dialog" disabled={busy} onClick={onCancel}>Cancel</button>
        </div>
      </div>
    </div>
  );
}
