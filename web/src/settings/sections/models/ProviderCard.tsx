// One provider, a screen of its own (models.md section 7.3): its name, its switch and Test connection in the header;
// then its models, its connection (a field saves as it is left: one `PUT` each), credentials, usage and Delete.
import { useRef, useState, type KeyboardEvent } from "react";
import { api, type ProviderView, type Settings, type Template } from "../../../api";
import { Badge, Confirm, GroupCard, Toggle } from "../../ui";
import DetailPage from "../../parts/DetailPage";
import Dropdown from "../../Dropdown";
import { Logo } from "./Catalog";
import CredentialsBlock from "./CredentialsBlock";
import ModelList from "./ModelList";
import { testModel } from "./modelTest";
import UsageBlock from "./UsageBlock";
import { apiFormatOptions, type Run } from "./present";
import { statusOf, STATUS_LABEL, STATUS_TONE } from "./shared";

export default function ProviderCard({
  p,
  template,
  settings,
  busy,
  switching,
  run,
  reload,
  onBack,
  onEnabled,
  onDelete,
}: {
  p: ProviderView;
  template?: Template;
  settings?: Settings;
  busy: boolean;
  /** The switch waits for its answer. */
  switching: boolean;
  run: Run;
  /** The providers are read again after a field was saved. */
  reload: () => void;
  onBack: () => void;
  onEnabled: (enabled: boolean) => void;
  onDelete: () => void;
}) {
  const [name, setName] = useState(p.name);
  const [baseUrl, setBaseUrl] = useState(p.api.baseUrl);
  const [key, setKey] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [askDelete, setAskDelete] = useState(false);
  const [testing, setTesting] = useState(false);
  const [note, setNote] = useState<{ text: string; failed: boolean } | null>(null);
  // Escape puts a field back; the blur that follows must not save it.
  const skip = useRef(false);
  const custom = p.templateId === "custom";
  const st = statusOf(p);

  /** One `PUT` for one field. The line under the card says how it went. */
  const saveField = async (body: Record<string, unknown>): Promise<boolean> => {
    try {
      await api.put(`/api/providers/${p.id}`, body);
      setNote({ text: "Saved", failed: false });
      reload();
      return true;
    } catch (e) {
      setNote({ text: `Not saved: ${e instanceof Error ? e.message : String(e)}`, failed: true });
      return false;
    }
  };
  /** The same toast as a model's, named by the provider alone (models.md section 17). */
  const test = async () => {
    setTesting(true);
    try {
      const r = await testModel(p);
      if (r.unlocked || !r.ok) reload();
    } finally {
      setTesting(false);
    }
  };
  const saveKey = async () => {
    // The field is cleared after its save.
    if (key.trim() && (await saveField({ apiKey: key.trim() }))) setKey("");
  };
  /** On leaving a field: one `PUT` when it changed. After Escape there is nothing to save. */
  const leave = (changed: boolean, save: () => unknown) => () => {
    if (skip.current) {
      skip.current = false;
      return;
    }
    if (changed) void save();
  };
  /** Enter saves (the blur does); Escape puts the stored value back. */
  const onKey = (revert: () => void) => (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Enter") e.currentTarget.blur();
    else if (e.key === "Escape") {
      e.preventDefault();
      skip.current = true;
      revert();
      e.currentTarget.blur();
    }
  };

  return (
    <DetailPage
      back={{ label: "providers", onBack }}
      title={
        <span className="pv-title">
          <Logo name={p.name || "?"} />
          <input className="pv-title-input" aria-label="Provider name" value={name} onChange={(e) => setName(e.target.value)} onBlur={leave(name !== p.name, () => saveField({ name }))} onKeyDown={onKey(() => setName(p.name))} />
        </span>
      }
      state={
        <>
          <Badge tone={STATUS_TONE[st]}>{STATUS_LABEL[st]}</Badge>
          <Toggle label="Enabled" checked={p.enabled} disabled={busy || switching} onChange={onEnabled} />
        </>
      }
      actions={
        <button disabled={busy || testing} aria-busy={testing} onClick={() => void test()}>
          {testing && <span className="spinner" aria-hidden="true" />}
          Test connection
        </button>
      }
    >
      <div className="pv-provider">
        {p.lastError && <div className="pv-feedback bad">{p.lastError}</div>}
        {note && (
          <div className={`pv-feedback ${note.failed ? "bad" : "ok"}`} role="status">
            {note.text}
          </div>
        )}

        <section className="ui-card" aria-label="Models">
          <ModelList p={p} template={template} settings={settings} busy={busy} run={run} reload={reload} />
        </section>

        <GroupCard title="Connection">
          <div className="pv-form">
          <div className="pv-field">
            <span id="pv-api-format">API format</span>
            <Dropdown id="pv-api-format-value" ariaLabel="API format" value={p.api.type} options={apiFormatOptions()} onChange={(type) => void saveField({ apiType: type })} />
          </div>
          <label className="pv-field">
            <span>Base URL</span>
            <input
              value={custom ? baseUrl : p.api.baseUrl}
              readOnly={!custom}
              title={custom ? undefined : "The address of its template (read only)"}
              placeholder={template?.api.baseUrl || "https://api.example.com/v1"}
              onChange={(e) => setBaseUrl(e.target.value)}
              onBlur={leave(baseUrl !== p.api.baseUrl, () => saveField({ baseUrl }))}
              onKeyDown={onKey(() => setBaseUrl(p.api.baseUrl))}
            />
          </label>
          <label className="pv-field">
            <span>API key</span>
            <span className="pv-key">
              <input
                type={showKey ? "text" : "password"}
                autoComplete="off"
                aria-label="API key"
                placeholder={p.hasKey ? `Stored (${p.apiKeyMasked}) - type to replace` : "Paste the API key"}
                value={key}
                onChange={(e) => {
                  setKey(e.target.value);
                  skip.current = false;
                }}
                onBlur={leave(key.trim() !== "", saveKey)}
                onKeyDown={onKey(() => setKey(""))}
              />
              <button type="button" onClick={() => setShowKey(!showKey)}>
                {showKey ? "Hide" : "Show"}
              </button>
            </span>
            {template?.keyUrl && (
              <a className="hint" href={template.keyUrl} target="_blank" rel="noreferrer">
                Get a key
              </a>
            )}
          </label>
            <div className="row">
              <button disabled={busy} onClick={() => void run("Fetch models", async () => void (await api.post(`/api/providers/${p.id}/fetch-models`)))}>
                Fetch models
              </button>
            </div>
          </div>
        </GroupCard>

        <CredentialsBlock p={p} reload={reload} />

        <UsageBlock p={p} />

        <GroupCard title="Delete" description="Removes the provider and its models from KAgent.">
          <div className="row">
            <button className="danger" disabled={busy} onClick={() => setAskDelete(true)}>
              Delete
            </button>
          </div>
        </GroupCard>
      </div>

      {askDelete && (
        <Confirm
          title={`Delete ${p.name}?`}
          body="Its API key is removed from the keyring. A role given to one of its models has to be given to another."
          confirmLabel="Delete"
          danger
          onCancel={() => setAskDelete(false)}
          onConfirm={() => {
            setAskDelete(false);
            onDelete();
          }}
        />
      )}
    </DetailPage>
  );
}
