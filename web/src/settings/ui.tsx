// The shared parts of a settings page (ui-settings.md section 4). This file exports
// components only, so fast refresh keeps working; hooks live in the .ts files next to it.
import { useContext, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { useSettingPatch } from "./useSettingPatch";
import { useFocusTrap } from "./useFocusTrap";
import { RowNamesContext, useRowNames } from "./rowNames";
import { ParentTitle } from "./parts/parentTitle";

/** The frame of a page: a fixed header (title, description, actions, save result) over the scrolling body. `above` takes the place of the parent's line
 * over the title and `state` stands beside it (`DetailPage`). */
export function SectionPage({ title, description, actions, above, state, wide = false, children }: { title: ReactNode; description?: string; actions?: ReactNode; above?: ReactNode; state?: ReactNode; wide?: boolean; children: ReactNode }) {
  const parent = useContext(ParentTitle);
  return (
    <div className={`ui-section-page${wide ? " wide" : ""}`}>
      <header className="ui-section-head">
        <div className="ui-section-head-inner">
          <div className="ui-section-text">
            {above ?? (parent && <p className="ui-section-parent">{parent}</p>)}
            <div className="ui-section-title">
              <h2>{title}</h2>
              {state}
            </div>
            {description && <p className="hint">{description}</p>}
          </div>
          <div className="ui-section-actions">
            <SaveStatus />
            {actions}
          </div>
        </div>
      </header>
      <div className="ui-section-scroll" data-scroll-root="page">
        <div className="ui-section">{children}</div>
      </div>
    </div>
  );
}

/** The result of the last save or page action, in the header of every page. */
function SaveStatus() {
  const { busy, error, note, savedAt } = useSettingPatch();
  const [now, setNow] = useState(0);
  // "Saved" shows for 2.5 s.
  useEffect(() => {
    if (!savedAt) return;
    const t = setTimeout(() => {
      setNow(Date.now());
    }, 2500);
    return () => {
      clearTimeout(t);
    };
  }, [savedAt]);
  const saved = !!savedAt && now < savedAt;
  // `error` is null until a save is refused, even when the reason is empty.
  const failed = error !== null;
  const text = busy ? "Saving..." : failed ? `Not saved: ${error}` : (note?.text ?? (saved ? "Saved" : ""));
  const tone = busy ? "neutral" : failed || note?.failed ? "bad" : saved ? "ok" : "accent";
  return text ? (
    <span className={`ui-status ui-${tone}`} role="status">
      {text}
    </span>
  ) : null;
}

/** One card of related rows. */
export function GroupCard({ title, description, id, children }: { title?: string; description?: string; id?: string; children: ReactNode }) {
  return (
    <section className="ui-card" id={id}>
      {(title || description) && (
        <header className="ui-card-head">
          {title && <h3>{title}</h3>}
          {description && <p className="hint">{description}</p>}
        </header>
      )}
      {children}
    </section>
  );
}

/** A label and a hint on the left, the control on the right. `stacked` puts the control under the text. */
export function Row({ label, hint, children, stacked }: { label: string; hint?: string; children: ReactNode; stacked?: boolean }) {
  const id = useId();
  const names = { labelId: `${id}-label`, hintId: hint ? `${id}-hint` : undefined };
  return (
    <div className={`ui-row${stacked ? " stacked" : ""}`}>
      <div className="ui-row-text">
        <span className="ui-row-label" id={names.labelId}>{label}</span>
        {hint && <span className="hint" id={names.hintId}>{hint}</span>}
      </div>
      <div className="ui-row-control">
        <RowNamesContext value={names}>{children}</RowNamesContext>
      </div>
    </div>
  );
}

/** A label above one control. The `<label>` holds the text and the control, the hint stands outside it. With `group` there is no `<label>`:
 * for a `Select`, a `Dropdown`, a `ChooserField` or a child that holds a button, which a click on the label would otherwise press. */
export function Field({ label, hint, group, children }: { label: string; hint?: string; group?: boolean; children: ReactNode }) {
  const id = useId();
  const names = { labelId: `${id}-label`, hintId: hint ? `${id}-hint` : undefined };
  const inner = (
    <>
      <span className="ui-field-label" id={names.labelId}>{label}</span>
      <RowNamesContext value={names}>{children}</RowNamesContext>
    </>
  );
  return (
    <div className="ui-field" role={group ? "group" : undefined} aria-labelledby={group ? names.labelId : undefined}>
      {group ? inner : <label>{inner}</label>}
      {hint && <span className="hint" id={names.hintId}>{hint}</span>}
    </div>
  );
}

/** A switch. With `label` its text names it; with `title`, that does; in a `Row` or `Field` without either, the row's label. */
export function Toggle({ checked, onChange, label, disabled, title }: { checked: boolean; onChange: (checked: boolean) => void; label?: string; disabled?: boolean; title?: string }) {
  const { labelId, hintId } = useRowNames();
  const byRow = !label && !title && !!labelId;
  const name = label ?? title ?? (checked ? "On" : "Off");
  return (
    <label className={`ui-toggle${label ? "" : " bare"}`}>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        aria-label={label || byRow ? undefined : name}
        aria-labelledby={byRow ? labelId : undefined}
        aria-describedby={hintId}
        onChange={(e) => onChange(e.target.checked)}
      />
      <span className="ui-toggle-track" aria-hidden="true" />
      {label && <span className="ui-toggle-label">{label}</span>}
    </label>
  );
}

const TONES = ["neutral", "ok", "warn", "bad", "accent", "caution"] as const;
export type BadgeTone = (typeof TONES)[number];

/** A small pill: a state, a source, a role. */
export function Badge({ tone = "neutral", children }: { tone: BadgeTone; children: ReactNode }) {
  return <span className={`ui-badge ui-${tone}`}>{children}</span>;
}

/** An empty list. */
export function EmptyState({ title, hint, actions }: { title: string; hint?: string; actions?: ReactNode }) {
  return (
    <div className="ui-empty">
      <div className="ui-empty-title">{title}</div>
      {hint && <p className="hint">{hint}</p>}
      {actions && <div className="row">{actions}</div>}
    </div>
  );
}

/** A dialog that asks first (it replaces the native `confirm`). Escape and a click outside cancel. */
export function Confirm({
  title,
  body,
  confirmLabel,
  danger,
  onConfirm,
  onCancel,
}: {
  title: string;
  body: string;
  confirmLabel: string;
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const titleId = useId();
  const box = useRef<HTMLDivElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const confirm = useRef<HTMLButtonElement>(null);
  // A dangerous dialog opens on Cancel, so Enter alone does nothing.
  useFocusTrap(box, onCancel, danger ? cancel : confirm);
  return (
    <RowNamesContext value={{}}>
      <div
        className="ui-confirm-backdrop"
        onClick={(e) => {
          if (e.target === e.currentTarget) onCancel();
        }}
      >
        <div ref={box} className="ui-confirm" role="alertdialog" aria-modal="true" aria-labelledby={titleId}>
          <h3 id={titleId}>{title}</h3>
          <p>{body}</p>
          <div className="row">
            <button type="button" ref={cancel} onClick={onCancel}>
              Cancel
            </button>
            <button type="button" ref={confirm} className={danger ? "danger" : "primary"} onClick={onConfirm}>
              {confirmLabel}
            </button>
          </div>
        </div>
      </div>
    </RowNamesContext>
  );
}

/** A list on the left, the selected item on the right. It keeps the `.pv-*` rules of index.css. */
export function ListDetail<T>({
  items,
  keyOf,
  selectedKey,
  onSelect,
  renderRow,
  detail,
  actions,
  label,
  empty,
}: {
  items: T[];
  keyOf: (item: T) => string;
  selectedKey: string | null;
  onSelect: (item: T) => void;
  renderRow: (item: T) => ReactNode;
  detail: ReactNode;
  /** Buttons under the list, an add button. */
  actions?: ReactNode;
  /** What the list holds, for screen readers. */
  label: string;
  /** Shown instead of an empty list. */
  empty: string;
}) {
  return (
    <div className="pv-layout ld">
      <nav className="pv-nav" aria-label={label}>
        {items.map((item) => {
          const key = keyOf(item);
          return (
            <button
              key={key}
              className={`pv-nav-item${key === selectedKey ? " active" : ""}`}
              aria-current={key === selectedKey ? "page" : undefined}
              onClick={() => onSelect(item)}
            >
              {renderRow(item)}
            </button>
          );
        })}
        {items.length === 0 && <div className="hint pv-nav-empty">{empty}</div>}
        {actions}
      </nav>
      <section className="pv-detail">{detail}</section>
    </div>
  );
}
