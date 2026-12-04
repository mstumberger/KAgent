// The checks of a definition in the form (workflows.md section 16.2): the owner writes each command as one argument per line, a folder,
// a time limit, Required, and the extra variables it gets. The daemon's validator decides; its sentence is shown under the check it names.
import { useRef, useState } from "react";
import type { CheckCommand } from "./api";

interface Props {
  checks: CheckCommand[];
  /** The daemon's sentence and the check it names (`checks[1]...`), or -1 for the list. */
  error?: { at: number; text: string };
  onChange: (checks: CheckCommand[]) => void;
}

const lines = (argv: string[]) => argv.join("\n");
const argvOf = (text: string) => text.split("\n").filter((l) => l.length > 0);
const namesOf = (text: string) => text.split(/[\s,]+/).filter((n) => n.length > 0);

function Check({ check, index, count, error, onChange, onRemove, onMove }: { check: CheckCommand; index: number; count: number; error?: string; onChange: (c: CheckCommand) => void; onRemove: () => void; onMove: (by: -1 | 1) => void }) {
  // The text areas keep what is typed (a blank line, a trailing comma) and give the list to the definition.
  const [argvText, setArgvText] = useState(lines(check.argv));
  const [envText, setEnvText] = useState((check.env ?? []).join(", "));
  const set = (patch: Partial<CheckCommand>) => onChange({ ...check, ...patch });
  const n = index + 1;
  return (
    <fieldset className="wf-step wf-check" data-check={index} aria-invalid={!!error}>
      <legend>
        <span className="wf-step-n">{n}</span> check
      </legend>
      <div className="wf-step-fields">
        <label className="ui-field">
          <span className="ui-field-label">Name</span>
          <input value={check.name} aria-label={`Check ${n} name`} onChange={(e) => set({ name: e.target.value })} />
        </label>
        <label className="ui-field">
          <span className="ui-field-label">Command</span>
          <textarea
            rows={3}
            value={argvText}
            spellCheck={false}
            aria-label={`Check ${n} command, one argument per line`}
            onChange={(e) => {
              setArgvText(e.target.value);
              set({ argv: argvOf(e.target.value) });
            }}
          />
          <span className="hint">One argument per line, no shell: write `sh` and `-c` on their own lines to use one.</span>
        </label>
        <label className="ui-field">
          <span className="ui-field-label">Folder</span>
          <input value={check.cwd ?? ""} placeholder="the task's folder" aria-label={`Check ${n} folder`} onChange={(e) => set({ cwd: e.target.value.trim() === "" ? null : e.target.value })} />
          <span className="hint">A subfolder of the task's folder, or empty.</span>
        </label>
        <label className="ui-field">
          <span className="ui-field-label">Time limit (seconds)</span>
          <input type="number" min={1} max={3600} value={check.timeout ?? 600} aria-label={`Check ${n} time limit`} onChange={(e) => set({ timeout: Number(e.target.value) })} />
        </label>
        <label className="ui-field">
          <span className="ui-field-label">Extra variables</span>
          <input
            value={envText}
            placeholder="none"
            aria-label={`Check ${n} extra variables`}
            onChange={(e) => {
              setEnvText(e.target.value);
              set({ env: namesOf(e.target.value) });
            }}
          />
          <span className="hint">Names from KAgent's environment, such as SSH_AUTH_SOCK. Never a key, a token or a KAGENT_ name.</span>
        </label>
        <label className="ui-toggle-line">
          <input type="checkbox" checked={check.required !== false} aria-label={`Check ${n} is required`} onChange={(e) => set({ required: e.target.checked })} />
          <span>Required: a failure sends the task back to the implementer</span>
        </label>
      </div>
      {error && (
        <p className="ui-inline-bad" role="alert" data-error={`checks[${index}]`}>
          {error}
        </p>
      )}
      <div className="row wf-step-actions">
        <button type="button" disabled={index === 0} aria-label={`Move check ${n} up`} onClick={() => onMove(-1)}>
          Up
        </button>
        <button type="button" disabled={index === count - 1} aria-label={`Move check ${n} down`} onClick={() => onMove(1)}>
          Down
        </button>
        <button type="button" className="danger" aria-label={`Remove check ${n}`} onClick={onRemove}>
          Remove
        </button>
      </div>
    </fieldset>
  );
}

export default function ChecksEditor({ checks, error, onChange }: Props) {
  // A key per check that follows it when it moves or another is removed: each card keeps its own typed text.
  const counter = useRef(checks.length);
  const [keys, setKeys] = useState<number[]>(() => checks.map((_, i) => i));
  const move = (i: number, by: -1 | 1) => {
    const next = [...checks];
    [next[i], next[i + by]] = [next[i + by], next[i]];
    const k = [...keys];
    [k[i], k[i + by]] = [k[i + by], k[i]];
    setKeys(k);
    onChange(next);
  };
  return (
    <section className="wf-checks" aria-label="Checks">
      <h4>Checks</h4>
      <p className="hint">
        KAgent runs these itself after each implementer round, in the task's folder, before the reviewer, as you and without a sandbox. A run
        asks you to approve each exact command once per project; a changed command asks again.
      </p>
      {error && error.at < 0 && (
        <p className="ui-inline-bad" role="alert" data-error="checks">
          {error.text}
        </p>
      )}
      {checks.map((c, i) => (
        <Check
          key={keys[i] ?? `extra-${i}`}
          check={c}
          index={i}
          count={checks.length}
          error={error && error.at === i ? error.text : undefined}
          onChange={(next) => onChange(checks.map((x, j) => (j === i ? next : x)))}
          onRemove={() => {
            setKeys(keys.filter((_, j) => j !== i));
            onChange(checks.filter((_, j) => j !== i));
          }}
          onMove={(by) => move(i, by)}
        />
      ))}
      <div className="row">
        <button
          type="button"
          disabled={checks.length >= 8}
          onClick={() => {
            setKeys([...keys, counter.current++]);
            onChange([...checks, { name: `check ${checks.length + 1}`, argv: [], cwd: null, timeout: 600, required: true, env: [] }]);
          }}
        >
          Add check
        </button>
      </div>
    </section>
  );
}
