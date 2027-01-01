// Add a thing to check. The daemon makes the rules (inside your home folder, a plain host name); its refusal stands under the field.
import { useState, type FormEvent } from "react";
import Select from "../Select";
import { Field, GroupCard } from "../ui";
import { why, type Kind } from "./api";

const WHAT: Record<Kind, { label: string; hint: string; placeholder: string }> = {
  repo: { label: "Folder", hint: "A folder with git inside your home folder, like ~/code/shop.", placeholder: "~/code/my-project" },
  site: { label: "Website name", hint: "Only the name, like example.org: no https and no path. You prove it is yours in the next step.", placeholder: "example.org" },
  server: { label: "Server name", hint: "The short name of the server in your SSH settings. It can be listed now; checking it is not built yet.", placeholder: "my-server" },
};

export default function AddTarget({ onAdd }: { onAdd: (body: { kind: Kind; value: string; label: string }) => Promise<unknown> }) {
  const [kind, setKind] = useState<Kind>("repo");
  const [value, setValue] = useState("");
  const [label, setLabel] = useState("");
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const add = (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setProblem("");
    onAdd({ kind, value: value.trim(), label: label.trim() }).then(
      () => {
        setBusy(false);
        setValue("");
        setLabel("");
      },
      (err: unknown) => {
        setBusy(false);
        setProblem(why(err));
      },
    );
  };
  return (
    <GroupCard title="Add something to check" description="Only add things that are yours.">
      <form className="ui-form" onSubmit={add}>
        <Field label="Kind" group>
          <Select
            aria-label="Kind"
            value={kind}
            onChange={(e) => {
              setKind(e.target.value as Kind);
              setProblem("");
            }}
          >
            <option value="repo">Code folder</option>
            <option value="site">Website</option>
            <option value="server">Server</option>
          </Select>
        </Field>
        <Field label={WHAT[kind].label} hint={WHAT[kind].hint}>
          <input name="sc-value" value={value} spellCheck={false} autoComplete="off" placeholder={WHAT[kind].placeholder} onChange={(e) => setValue(e.target.value)} />
        </Field>
        {problem && (
          <p className="ui-inline-bad" role="alert">
            {problem}
          </p>
        )}
        <Field label="Your name for it" hint="Optional, at most 60 characters.">
          <input name="sc-label" value={label} maxLength={60} autoComplete="off" onChange={(e) => setLabel(e.target.value)} />
        </Field>
        <div className="row">
          <button className="primary" type="submit" disabled={busy || !value.trim()}>
            Add
          </button>
        </div>
      </form>
    </GroupCard>
  );
}
