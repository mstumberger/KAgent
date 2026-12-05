// The editor of one allowed command (allow-list.md section 8): the program, one row per argument, an optional trailing
// list and a note. The daemon decides; its refusal is shown under the form word for word.
import { useState } from "react";
import Select from "../Select";
import { blank, KINDS, type EntryInput, type Pattern, type PatternKind } from "./api";

/** The words of a `oneOf`, typed with commas: the text is kept as typed, the words go to the draft. */
function OneOf({ p, onChange, label }: { p: Extract<Pattern, { kind: "oneOf" }>; onChange: (p: Pattern) => void; label: string }) {
  const [text, setText] = useState(p.values.join(", "));
  return (
    <input
      aria-label={`${label}: the words, separated by commas`}
      value={text}
      placeholder="--oneline, --stat"
      onChange={(e) => {
        setText(e.target.value);
        onChange({ ...p, values: e.target.value.split(",").map((v) => v.trim()).filter(Boolean) });
      }}
    />
  );
}

function PatternInput({ p, onChange, label }: { p: Pattern; onChange: (p: Pattern) => void; label: string }) {
  switch (p.kind) {
    case "literal":
      return <input aria-label={`${label}: the word`} value={p.value} placeholder="status" onChange={(e) => onChange({ ...p, value: e.target.value })} />;
    case "oneOf":
      return <OneOf p={p} onChange={onChange} label={label} />;
    case "integer":
      return (
        <span className="al-range">
          <input aria-label={`${label}: from`} type="number" min={0} value={p.min} onChange={(e) => onChange({ ...p, min: Math.max(0, Number(e.target.value) || 0) })} />
          <span className="hint">to</span>
          <input aria-label={`${label}: to`} type="number" min={0} value={p.max} onChange={(e) => onChange({ ...p, max: Math.max(0, Number(e.target.value) || 0) })} />
        </span>
      );
    case "path":
      return <input aria-label={`${label}: the folder`} value={p.under} placeholder="/home/you/projects" onChange={(e) => onChange({ ...p, under: e.target.value })} />;
    case "name":
      return <span className="hint">letters, digits and . _ + @ : -</span>;
  }
}

function KindSelect({ kind, onChange, label }: { kind: PatternKind; onChange: (k: PatternKind) => void; label: string }) {
  return (
    <Select aria-label={`${label}: kind`} value={kind} onChange={(e) => onChange(e.target.value as PatternKind)}>
      {KINDS.map((k) => (
        <option key={k.kind} value={k.kind}>
          {k.label}
        </option>
      ))}
    </Select>
  );
}

export function EntryForm({ start, onSave, onCancel }: { start: EntryInput; onSave: (e: EntryInput) => Promise<string | null>; onCancel: () => void }) {
  const [draft, setDraft] = useState<EntryInput>(start);
  const [error, setError] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const setArg = (i: number, p: Pattern) => setDraft({ ...draft, args: draft.args.map((a, j) => (j === i ? p : a)) });
  const submit = async () => {
    setWorking(true);
    setError(await onSave(draft));
    setWorking(false);
  };
  return (
    <form
      className="al-form"
      aria-label="Allowed command"
      onSubmit={(e) => {
        e.preventDefault();
        if (draft.program.trim()) void submit();
      }}
    >
      <label className="al-field">
        <span className="hint">Program (a name looked up in /usr/bin and the other system folders, or an absolute path)</span>
        <input aria-label="Program" value={draft.program} placeholder="git" onChange={(e) => setDraft({ ...draft, program: e.target.value })} />
      </label>
      <div className="al-args" role="group" aria-label="Arguments">
        {draft.args.length === 0 && <span className="hint">No arguments: the program alone.</span>}
        {draft.args.map((p, i) => (
          <div key={i} className="al-arg">
            <span className="hint al-n">{i + 1}</span>
            <KindSelect kind={p.kind} label={`Argument ${i + 1}`} onChange={(k) => setArg(i, blank(k))} />
            <PatternInput p={p} label={`Argument ${i + 1}`} onChange={(q) => setArg(i, q)} />
            <button type="button" aria-label={`Remove argument ${i + 1}`} onClick={() => setDraft({ ...draft, args: draft.args.filter((_, j) => j !== i) })}>
              Remove
            </button>
          </div>
        ))}
        <div>
          <button type="button" disabled={draft.args.length >= 16} onClick={() => setDraft({ ...draft, args: [...draft.args, blank("literal")] })}>
            Add argument
          </button>
        </div>
      </div>
      <label className="al-check">
        <input type="checkbox" checked={draft.rest !== null} onChange={(e) => setDraft({ ...draft, rest: e.target.checked ? { pattern: blank("path"), max: 4 } : null })} />
        Then up to a number of more arguments of one kind
      </label>
      {draft.rest && (
        <div className="al-arg">
          <span className="hint al-n">up to</span>
          <input aria-label="Trailing list: at most" type="number" min={1} max={32} value={draft.rest.max} onChange={(e) => setDraft({ ...draft, rest: { ...draft.rest!, max: Number(e.target.value) || 1 } })} />
          <KindSelect kind={draft.rest.pattern.kind} label="Trailing list" onChange={(k) => setDraft({ ...draft, rest: { ...draft.rest!, pattern: blank(k) } })} />
          <PatternInput p={draft.rest.pattern} label="Trailing list" onChange={(q) => setDraft({ ...draft, rest: { ...draft.rest!, pattern: q } })} />
        </div>
      )}
      <label className="al-field">
        <span className="hint">Note (yours; the agent never reads it)</span>
        <input aria-label="Note" value={draft.note} maxLength={200} onChange={(e) => setDraft({ ...draft, note: e.target.value })} />
      </label>
      {error && (
        <p className="al-error" role="alert">
          Not saved: {error}
        </p>
      )}
      <div className="row">
        <button className="primary" type="submit" disabled={!draft.program.trim() || working}>
          Save
        </button>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </form>
  );
}
