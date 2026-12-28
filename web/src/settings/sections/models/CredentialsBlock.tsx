// The named credentials of a provider (routes.md section 4): the names (never a key), Remove, and "Add credential", a dialog that
// says the rule in one sentence. A key is sent once and is not shown again.
import { useState } from "react";
import { api, type ProviderView } from "../../../api";
import Dialog from "../../dialog";
import { Badge, Confirm } from "../../ui";
import "./routes.css";

/** Said in the dialog (routes.md section 5). */
export const RULE = "Add a key that is yours to use (a work key and a personal key, for example); KAgent does not create accounts or rotate identities to multiply a free quota.";
const NAME = /^[A-Za-z0-9._-]{1,32}$/;

function AddCredential({ p, taken, onClose, onAdded }: { p: ProviderView; taken: string[]; onClose: () => void; onAdded: () => void }) {
  const [name, setName] = useState("");
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const ok = NAME.test(name) && !taken.includes(name) && key.trim() !== "";
  const add = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.post(`/api/providers/${p.id}/credentials`, { name, apiKey: key });
      onAdded();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={`Add a credential to ${p.name}`}
      onClose={onClose}
      footer={
        <>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button type="button" className="primary" disabled={busy || !ok} onClick={() => void add()}>
            Add credential
          </button>
        </>
      }
    >
      <p className="cr-rule" data-rule="true">
        {RULE}
      </p>
      <form
        className="ui-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (ok && !busy) void add();
        }}
      >
        <label className="ui-field">
          <span className="ui-field-label">Name</span>
          <input aria-label="Credential name" placeholder="work" value={name} maxLength={32} autoComplete="off" onChange={(e) => setName(e.target.value.trim())} />
        </label>
        <label className="ui-field">
          <span className="ui-field-label">API key</span>
          <input aria-label="Credential key" type="password" autoComplete="new-password" value={key} onChange={(e) => setKey(e.target.value)} />
        </label>
        {name && !NAME.test(name) && <span className="ui-inline-bad">1 to 32 letters, digits, '.', '_' or '-'.</span>}
        {taken.includes(name) && <span className="ui-inline-bad">This provider has a credential with that name.</span>}
        {error && <span className="ui-inline-bad">{error}</span>}
      </form>
    </Dialog>
  );
}

export default function CredentialsBlock({ p, reload }: { p: ProviderView; reload: () => void }) {
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const list = p.credentials ?? [];
  return (
    <section className="ui-card cr" aria-label="Credentials">
      <h4 className="cr-title">Credentials</h4>
      <span className="hint">The key above is this provider's default. A route can name another key you hold, by its name.</span>
      {list.map((c) => (
        <div className="cr-row" key={c.name} data-credential={c.name}>
          <span>{c.name}</span>
          <Badge tone={c.hasKey ? "ok" : "warn"}>{c.hasKey ? "key stored" : "no key"}</Badge>
          <span className="spacer" />
          <button type="button" aria-label={`Remove credential ${c.name}`} onClick={() => setRemoving(c.name)}>
            Remove
          </button>
        </div>
      ))}
      {error && <span className="ui-inline-bad">{error}</span>}
      <div className="row">
        <button type="button" onClick={() => setAdding(true)}>
          Add credential
        </button>
      </div>
      {adding && (
        <AddCredential
          p={p}
          taken={list.map((c) => c.name)}
          onClose={() => setAdding(false)}
          onAdded={() => {
            setAdding(false);
            reload();
          }}
        />
      )}
      {removing && (
        <Confirm
          title={`Remove credential ${removing}?`}
          body="Its key is removed from the keyring. A route that names it has to be changed first."
          confirmLabel="Remove"
          danger
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const name = removing;
            setRemoving(null);
            setError(null);
            void api.del(`/api/providers/${p.id}/credentials/${encodeURIComponent(name)}`).then(reload, (e: unknown) => setError(e instanceof Error ? e.message : String(e)));
          }}
        />
      )}
    </section>
  );
}
