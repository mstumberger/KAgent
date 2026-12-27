// The draft of one card (ui-settings.md section 27, R10 to R12). What the owner typed stays across store updates; a field
// that was not touched follows the stored value. One `submit` sends only the changed keys; a refusal keeps the draft.
import { useRef, useState } from "react";

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** A typed value. `seen` is set once it was accepted: the stored value of that moment, which it covers until the store moves. */
interface Edit {
  value: unknown;
  seen?: { stored: unknown };
}

export function useCardForm<T extends object>({
  stored,
  check,
  save,
}: {
  /** Number inputs hold strings. */
  stored: T;
  /** Field to problem. */
  check?: (d: T) => Partial<Record<keyof T, string>>;
  /** `true` when the value was accepted. */
  save: (changed: Partial<T>, all: T) => Promise<boolean>;
}) {
  const [edits, setEdits] = useState<Partial<Record<keyof T, Edit>>>({});
  const [busy, setBusy] = useState(false);
  const saving = useRef(false);
  const keys = Object.keys(edits) as (keyof T)[];
  // Accepted and since read again: the stored value is what counts, so the edit goes (React renders again at once).
  const passed = keys.filter((k) => edits[k]?.seen && !same(edits[k]?.seen?.stored, stored[k]));
  if (passed.length)
    setEdits((prev) => {
      const next = { ...prev };
      for (const k of passed) delete next[k];
      return next;
    });

  const draft = { ...stored };
  const changed: Partial<T> = {};
  for (const k of keys) {
    const e = edits[k] as Edit;
    if (passed.includes(k)) continue;
    draft[k] = e.value as T[keyof T];
    if (!e.seen && !same(e.value, stored[k])) changed[k] = e.value as T[keyof T];
  }
  const dirty = Object.keys(changed).length > 0;
  const problems: Partial<Record<keyof T, string>> = {};
  for (const [k, v] of Object.entries(check?.(draft) ?? {})) if (v) problems[k as keyof T] = v as string;

  const set = (patch: Partial<T>) =>
    setEdits((prev) => {
      const next = { ...prev };
      for (const k of Object.keys(patch) as (keyof T)[]) {
        // Typed back to what is stored: the field counts as untouched again, and follows the store.
        if (same(patch[k], stored[k])) delete next[k];
        else next[k] = { value: patch[k] };
      }
      return next;
    });

  const submit = () => {
    if (saving.current || !dirty || Object.keys(problems).length) return;
    saving.current = true;
    setBusy(true);
    const sent = changed;
    const before = stored;
    void save(sent, draft)
      .catch(() => false)
      .then((ok) => {
        saving.current = false;
        setBusy(false);
        if (!ok) return;
        setEdits((prev) => {
          const next = { ...prev };
          // A field typed in again while the save ran stays unsaved.
          for (const k of Object.keys(sent) as (keyof T)[]) if (next[k] && same(next[k]?.value, sent[k])) next[k] = { value: sent[k], seen: { stored: before[k] } };
          return next;
        });
      });
  };

  const discard = () => setEdits({});

  return { draft, set, dirty, problems, busy, submit, discard };
}
