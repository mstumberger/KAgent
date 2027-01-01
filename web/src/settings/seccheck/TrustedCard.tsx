// The addresses that never raise an attack sign (security-checks.md section 19.1 G7), one per line.
import { useEffect, useState, type FormEvent } from "react";
import { Field, GroupCard } from "../ui";

export default function TrustedCard({ trusted, saving, onSigns }: { trusted: string[]; saving: boolean; onSigns: (patch: object) => Promise<string | null> }) {
  const [error, setError] = useState<string | null>(null);
  const [text, setText] = useState(trusted.join("\n"));
  // Another list: what stands there replaces what was typed over the old one. The refusal that told of it stays.
  const held = trusted.join("\n");
  useEffect(() => {
    setText(held);
  }, [held]);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const list = text.split(/\s+/).filter(Boolean);
    setError(await onSigns({ trusted: list }));
  };
  return (
    <GroupCard title="Trusted addresses" description="Your own addresses and monitoring: they never raise an attack sign on a watched server.">
      <form className="ui-form" onSubmit={(e) => void submit(e)}>
        <Field label="Addresses" hint="One per line: an address, or a network like 203.0.113.0/24. At most 50.">
          <textarea name="sc-trusted" value={text} rows={3} spellCheck={false} onChange={(e) => setText(e.target.value)} />
        </Field>
        {error && (
          <p className="ui-inline-bad" role="alert">
            {error}
          </p>
        )}
        <div className="row">
          <button type="submit" disabled={saving || text.split(/\s+/).filter(Boolean).join(" ") === trusted.join(" ")}>
            Save addresses
          </button>
        </div>
      </form>
    </GroupCard>
  );
}
