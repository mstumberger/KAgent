// Add a provider (models.md section 7.2): pick a template from the catalog, then give
// its key. The `custom` template asks for a name, an address and the message format.
// The key goes to the desktop keyring through the daemon; a local provider needs none.
import { useId, useState } from "react";
import type { NewProvider, ProviderView, Template } from "../../../api";
import Dropdown from "../../Dropdown";
import Catalog, { Logo } from "./Catalog";
import { apiFormatOptions } from "./present";

export default function AddProvider({
  templates,
  existing,
  busy,
  onAdd,
  onCancel,
}: {
  templates: Template[];
  existing: ProviderView[];
  busy: boolean;
  onAdd: (request: NewProvider) => void;
  onCancel?: () => void;
}) {
  const [pick, setPick] = useState<Template | null>(null);
  const formatId = useId();
  const [key, setKey] = useState("");
  const [name, setName] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [apiType, setApiType] = useState("openai-chat-completions");
  const [own, setOwn] = useState(false);
  const custom = pick?.id === "custom";
  // A llama.cpp router somewhere else (local-models.md section 13.8): its address, its key if it has one, and the owner's word that it
  // is their own machine. KAgent's own router is made by the daemon, not here.
  const router = pick?.id === "llama-router";
  // The owner's own Strata server (local-models.md section 13H): the address is filled in and can be changed, the key is optional.
  const strata = pick?.id === "strata";
  const local = !!pick && !custom && !router && (pick.api.type === "ollama-native" || pick.api.baseUrl.includes("127.0.0.1"));
  const ready = custom ? name.trim() !== "" && baseUrl.trim() !== "" : router || strata ? baseUrl.trim() !== "" : local || key.trim() !== "";
  const withKey = key.trim() ? { apiKey: key.trim() } : {};
  const choose = (t: Template) => {
    setPick(t);
    setBaseUrl(t.id === "strata" ? t.api.baseUrl : "");
  };
  const add = () => {
    if (!pick) return;
    if (router) {
      onAdd({ templateId: pick.id, baseUrl: baseUrl.trim(), ...(name.trim() ? { name: name.trim() } : {}), ...withKey, ...(own ? { machine: "own" as const } : {}) });
      return;
    }
    if (strata) {
      onAdd({ templateId: pick.id, baseUrl: baseUrl.trim(), ...withKey });
      return;
    }
    onAdd(custom ? { templateId: pick.id, name: name.trim(), baseUrl: baseUrl.trim(), apiType, ...withKey } : { templateId: pick.id, ...withKey });
  };
  return (
    <div className="pv-add">
      <div className="pv-detail-head">
        <h3>{custom ? "Create custom provider" : "Add model provider"}</h3>
        {onCancel && <button onClick={onCancel}>Back to providers</button>}
      </div>
      {!pick ? (
        <Catalog templates={templates} existing={existing} onPick={choose} />
      ) : (
        <div className="pv-form">
          <div className="pv-picked">
            <Logo name={pick.name} />
            <div>
              <div className="pv-cat-name">{pick.name}</div>
              <div className="hint">{custom ? "Any server with an OpenAI-style API: name it and say where it is." : pick.api.baseUrl}</div>
            </div>
            <button onClick={() => setPick(null)}>Change</button>
          </div>
          {custom && (
            <>
              <label className="pv-field">
                <span>Name</span>
                <input placeholder="My provider" value={name} autoFocus onChange={(e) => setName(e.target.value)} />
              </label>
              <label className="pv-field">
                <span>Base URL</span>
                <input placeholder="https://api.example.com/v1" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} />
              </label>
              <div className="pv-field">
                <span id={`${formatId}-label`}>API format</span>
                <Dropdown id={`${formatId}-value`} ariaLabel="API format" value={apiType} options={apiFormatOptions()} onChange={setApiType} />
              </div>
            </>
          )}
          {router && (
            <>
              <label className="pv-field">
                <span>Name (optional)</span>
                <input placeholder="llama.cpp on my desktop" value={name} onChange={(e) => setName(e.target.value)} />
              </label>
              <label className="pv-field">
                <span>Base URL</span>
                <input placeholder="http://192.168.1.20:8080/v1" value={baseUrl} autoFocus onChange={(e) => setBaseUrl(e.target.value)} />
              </label>
              <label className="pv-field pv-own">
                <input type="checkbox" checked={own} onChange={(e) => setOwn(e.target.checked)} />
                <span>This is my own machine</span>
                <span className="hint">Ticked, its models count as local: free, and allowed where only local models are. Leave it off for a server someone else runs.</span>
              </label>
            </>
          )}
          {strata && (
            <label className="pv-field">
              <span>Base URL</span>
              <input value={baseUrl} autoFocus onChange={(e) => setBaseUrl(e.target.value)} />
              <span className="hint">The address `strata launch` printed, with /v1 at the end.</span>
            </label>
          )}
          {(custom || strata || !local) && (
            <label className="pv-field">
              <span>API key{(custom || router || strata) && " (optional)"}</span>
              <input type="password" placeholder={custom || router || strata ? "None needed by some servers" : "Paste the API key"} value={key} autoFocus={!custom && !router && !strata} onChange={(e) => setKey(e.target.value)} />
              {pick.keyUrl && (
                <a className="hint" href={pick.keyUrl} target="_blank" rel="noreferrer">
                  Get a key
                </a>
              )}
            </label>
          )}
          <div className="row">
            <button className="primary" disabled={busy || !ready} onClick={add}>
              Add provider
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
