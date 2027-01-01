// Attack signs on this computer (security-checks.md section 19.7): the switch, the programs that may trust a certificate of their own
// and what the last look counted. Everything shown is a fixed sentence or a count of the daemon.
import { useEffect, useState, type FormEvent } from "react";
import { Field, GroupCard, Row, Toggle } from "../ui";
import type { ThisPc } from "./api";
import { moment } from "./words";

interface Props {
  thisPc: ThisPc;
  enabled: boolean;
  saving: boolean;
  onSigns: (patch: object) => Promise<string | null>;
}

const split = (text: string) => text.split(/\s+/).filter(Boolean);

export default function ThisPcCard({ thisPc, enabled, saving, onSigns }: Props) {
  const [error, setError] = useState<string | null>(null);
  const [text, setText] = useState(thisPc.trustedPrograms.join("\n"));
  // Another list: what stands there replaces what was typed over the old one. The refusal that told of it stays.
  const held = thisPc.trustedPrograms.join("\n");
  useEffect(() => {
    setText(held);
  }, [held]);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError(await onSigns({ trustedPrograms: split(text) }));
  };
  const last = thisPc.last;
  return (
    <GroupCard title="This computer" description="Signs on this computer that somebody may be reading its traffic or running an attack tool on it. They are leads, not proof.">
      <Row
        label="Watch this computer for attack signs"
        hint="About every 5 minutes KAgent looks at the running programs and the local ports. It only alerts: no program is stopped, nothing is changed and no request is sent to any port."
      >
        <Toggle title="Watch this computer for attack signs" checked={thisPc.on} disabled={saving} onChange={(on) => void onSigns({ thisPc: on }).then(setError)} />
      </Row>
      {thisPc.on && (
        <div role="status">
          {!enabled ? (
            <p className="hint">Not looked at: security checks are off.</p>
          ) : thisPc.stuck ? (
            <p className="hint">The last look did not finish. No other starts until it does.</p>
          ) : !last ? (
            <p className="hint">No look yet. The first one comes within a few minutes. With the background watchers switched off there is none.</p>
          ) : (
            <p className="hint">
              Last look, {moment(last.at)}. Programs seen: {last.processes}, of your own that could not be read: {last.unread}, past the limit: {last.beyond}. Certificate files left unread (over the limit): {last.certsSkipped}. Found: {last.found}.
            </p>
          )}
        </div>
      )}
      <form className="ui-form" onSubmit={(e) => void submit(e)}>
        <Field label="Programs with their own certificate" hint="One process name per line, such as a debugging proxy you run yourself. At most 50. A program is matched by its name, which any program can choose.">
          <textarea name="sc-programs" value={text} rows={3} spellCheck={false} onChange={(e) => setText(e.target.value)} />
        </Field>
        {error && (
          <p className="ui-inline-bad" role="alert">
            {error}
          </p>
        )}
        <div className="row">
          <button type="submit" disabled={saving || split(text).join(" ") === thisPc.trustedPrograms.join(" ")}>
            Save programs
          </button>
        </div>
      </form>
    </GroupCard>
  );
}
