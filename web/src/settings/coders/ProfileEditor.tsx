// The editor of a coder profile of the owner (coders.md section 3.1). Everything that can be chosen comes from the fixed tables the
// daemon sends: a flag is a checkbox or one of its listed values, an environment name a checkbox. The only text boxes are the name,
// the description and the model; the daemon checks all of them again.
import { useState, type FormEvent } from "react";
import { Field } from "../ui";
import { codersApi, type CoderProfileBody, type CoderProfileView, type CodersView, type CoderToolView } from "./api";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));
const LABEL: Record<CoderToolView["tool"], string> = { claude: "Claude Code", agy: "Antigravity", opencode: "OpenCode", codex: "Codex" };

/** What the form starts from: a new profile, a copy of one under a new name, or the owner's own to change. */
export interface EditorStart {
  kind: "new" | "copy" | "edit";
  from?: CoderProfileView;
}

export default function ProfileEditor({ view, start, onDone }: { view: CodersView; start: EditorStart; onDone: (changed: boolean) => void }) {
  const from = start.from;
  const editing = start.kind === "edit" && from;
  const [name, setName] = useState(editing ? from.name : from ? `${from.name}-copy` : "");
  const [description, setDescription] = useState(from?.description ?? "");
  const [tool, setTool] = useState<CoderToolView["tool"]>(from?.tool ?? "codex");
  const [mode, setMode] = useState<"plan" | "edit">(from?.mode ?? "edit");
  const [model, setModel] = useState(from?.model ?? "");
  const [flags, setFlags] = useState<Record<string, string | true>>(() => Object.fromEntries((from?.flags ?? []).map((f) => [f.flag, f.value ?? true])));
  const [env, setEnv] = useState<string[]>(from?.env ?? []);
  const [skip, setSkip] = useState(from?.skipPermissions ?? false);
  const [confirm, setConfirm] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const table = view.tables[tool];
  const nameOk = /^[a-z0-9][a-z0-9-]{0,63}$/.test(name);
  const modelOk = model === "" || /^[A-Za-z0-9][A-Za-z0-9._:/@+-]{0,99}$/.test(model);
  const skipOk = !skip || confirm.trim() === view.skipSentence;
  const valid = nameOk && modelOk && description.trim() !== "" && skipOk && !(skip && mode !== "edit");

  const chooseTool = (t: CoderToolView["tool"]) => {
    setTool(t);
    setFlags({});
    setEnv([]);
  };
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!valid || busy) return;
    const body: CoderProfileBody = {
      description: description.trim(),
      tool,
      mode,
      model: model.trim(),
      flags: table.flags.filter((f) => flags[f.flag] !== undefined).map((f) => (flags[f.flag] === true ? { flag: f.flag } : { flag: f.flag, value: String(flags[f.flag]) })),
      env: table.env.filter((n) => env.includes(n)),
      skipPermissions: skip,
      ...(skip ? { confirmSkip: confirm.trim() } : {}),
      ...(editing && name !== from.name ? { rename: name } : {}),
    };
    setBusy(true);
    setError("");
    try {
      await codersApi.save(editing ? from.name : name, body);
      onDone(true);
    } catch (err) {
      setError(why(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="ui-form cd-editor" aria-label="Coder profile" onSubmit={(e) => void submit(e)}>
      <h3>{editing ? `Edit ${from.name}` : start.kind === "copy" ? `Copy of ${from?.name}` : "New profile"}</h3>
      <Field label="Name" hint="Lower case letters, digits and hyphens. Workflows and project rules refer to it by this name.">
        <input type="text" aria-label="Profile name" value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <Field label="Description" hint="What this profile is for, in a sentence.">
        <input type="text" aria-label="Profile description" maxLength={500} value={description} onChange={(e) => setDescription(e.target.value)} />
      </Field>
      <fieldset className="cd-choice" aria-label="Tool">
        <legend>Tool</legend>
        {view.tools.map((t) => (
          <label key={t.tool}>
            <input type="radio" name="cd-tool" value={t.tool} checked={tool === t.tool} onChange={() => chooseTool(t.tool)} /> {LABEL[t.tool]}
          </label>
        ))}
      </fieldset>
      <fieldset className="cd-choice" aria-label="Mode">
        <legend>Mode</legend>
        <label>
          <input type="radio" name="cd-mode" value="plan" checked={mode === "plan"} onChange={() => setMode("plan")} /> plan: reads the project, changes nothing
        </label>
        <label>
          <input type="radio" name="cd-mode" value="edit" checked={mode === "edit"} onChange={() => setMode("edit")} /> edit: edits files in the project and runs its tests
        </label>
      </fieldset>
      <Field label="Model" hint="Empty: the tool's own default. Letters, digits and . _ : / @ + - only.">
        <input type="text" aria-label="Profile model" value={model} onChange={(e) => setModel(e.target.value)} />
      </Field>
      <fieldset className="cd-choice" aria-label="Flags" data-fixed="flags">
        <legend>Flags of {LABEL[tool]}</legend>
        {table.flags.length === 0 && <span className="hint">None: this tool has no flag a profile may carry.</span>}
        {table.flags.map((f) =>
          f.values.length === 0 ? (
            <label key={f.flag}>
              <input type="checkbox" data-flag={f.flag} checked={flags[f.flag] === true} onChange={(e) => setFlags((o) => { const n = { ...o }; if (e.target.checked) n[f.flag] = true; else delete n[f.flag]; return n; })} /> <code>{f.flag}</code>
            </label>
          ) : (
            <span key={f.flag} className="cd-valued">
              <code>{f.flag}</code>
              {["", ...f.values].map((v) => (
                <label key={v}>
                  <input type="radio" name={`cd-flag-${f.flag}`} data-flag={f.flag} value={v} checked={(flags[f.flag] ?? "") === v} onChange={() => setFlags((o) => { const n = { ...o }; if (v === "") delete n[f.flag]; else n[f.flag] = v; return n; })} /> {v === "" ? "not set" : v}
                </label>
              ))}
            </span>
          ),
        )}
      </fieldset>
      <fieldset className="cd-choice" aria-label="Environment" data-fixed="env">
        <legend>Environment names of {LABEL[tool]}</legend>
        {table.env.length === 0 && <span className="hint">None. The tool gets the short list KAgent always passes, and nothing from your environment besides.</span>}
        {table.env.map((n) => (
          <label key={n}>
            <input type="checkbox" data-env={n} checked={env.includes(n)} onChange={(e) => setEnv((o) => (e.target.checked ? [...o, n] : o.filter((x) => x !== n)))} /> <code>{n}</code>
          </label>
        ))}
        {table.env.length > 0 && <span className="hint">The value is the one KAgent itself has; it is never stored in the profile.</span>}
      </fieldset>
      <fieldset className="cd-choice cd-skip" aria-label="Skip the tool's checks">
        <legend>The tool's own permission checks</legend>
        <label>
          <input type="checkbox" data-skip="on" checked={skip} disabled={mode !== "edit"} onChange={(e) => setSkip(e.target.checked)} /> Skip them: this tool may do anything you can do
        </label>
        {skip && (
          <>
            <p className="ui-inline-bad">A profile that skips the checks is asked about on every call, never remembered, and refused in a workflow. To make it, type: {view.skipSentence}</p>
            <input type="text" aria-label="Confirmation sentence" value={confirm} onChange={(e) => setConfirm(e.target.value)} />
          </>
        )}
      </fieldset>
      {error && <p className="sb-error" role="alert" data-error="profile">{error}</p>}
      <div className="row">
        <button className="primary" type="submit" disabled={!valid || busy}>
          Save profile
        </button>
        <button type="button" onClick={() => onDone(false)}>
          Cancel
        </button>
        {!valid && <span className="ui-inline-bad">{!nameOk ? "The name is lower case letters, digits and hyphens." : !modelOk ? "The model has a character that is not allowed." : description.trim() === "" ? "Say what the profile is for." : "Type the sentence to skip the checks (edit mode only)."}</span>}
      </div>
    </form>
  );
}
