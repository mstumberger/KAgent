// The Jira card and the Work log files card of Settings -> Time tracker (time-tracker.md sections 12.3 and 12.4): the backend and its
// address, the credential (set or cleared here, never shown), Test (who am I, and nothing else), and the folder of the day files.
import { useEffect, useState } from "react";
import { api } from "../../api";
import { events } from "../../events";
import { notify } from "../../components/toasts";
import { useStore } from "../../store";
import { readJiraView } from "../../views/Time/api";
import CardState from "../form/CardState";
import { Field, GroupCard, Row, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useLoad } from "../useLoad";
import { useSettingPatch } from "../useSettingPatch";
import Select from "../Select";

const STATE: Record<string, string> = {
  notConfigured: "No backend is connected",
  ready: "Ready",
  refused: "The credential was refused",
  forbidden: "Jira says this account may not do that",
  unavailable: "Cannot reach Jira",
  rateLimited: "Jira asks to wait",
  serverError: "Jira failed",
  malformed: "Jira answered with something unreadable",
};

const fail = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function Jira() {
  const cfg = useStore().state?.settings?.tracker?.jira ?? {};
  const { save } = useSettingPatch();
  const [again, setAgain] = useState(0);
  const load = useLoad(() => readJiraView(), [again]);
  const view = load.data;
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [testNote, setTestNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [backend, setBackend, d1] = useDraft(cfg.backend ?? "auto");
  const [kind, setKind, d2] = useDraft(cfg.kind ?? "cloud");
  const [address, setAddress, d3] = useDraft(cfg.address ?? "");
  const [email, setEmail, d4] = useDraft(cfg.email ?? "");
  const [mcp, setMcp, d5] = useDraft(cfg.mcpServer ?? "");
  const [local, setLocal, d6] = useDraft(cfg.allowLocal ?? false);
  const dirty = d1 || d2 || d3 || d4 || d5 || d6;
  useEffect(() => {
    return events.on((ev) => {
      if (ev.type === "settingsChanged") setAgain((n) => n + 1);
    });
  }, []);
  const run = (what: Promise<unknown>) => {
    setBusy(true);
    what.then(
      () => {
        setBusy(false);
        load.reload();
      },
      (e) => {
        setBusy(false);
        notify(fail(e));
      },
    );
  };
  const test = () => {
    setBusy(true);
    setTestNote(null);
    api.post<{ ok: boolean; message: string }>("/api/time/jira/test").then(
      (r) => {
        setBusy(false);
        setTestNote({ ok: r.ok, text: r.message });
        load.reload();
      },
      (e) => {
        setBusy(false);
        setTestNote({ ok: false, text: fail(e) });
      },
    );
  };
  const chosen = view?.backend.chosen;
  return (
    <GroupCard title="Jira" description="How KAgent reads your worklogs. It only reads: nothing here writes to Jira. The credential is kept in the keyring for this address and is never shown.">
      <CardState load={load}>
        <Row label="State">
          <span data-testid="jira-card-state">
            {view ? `${STATE[view.state] ?? view.state}${chosen ? ` (backend: ${chosen})` : ""}` : "..."}
          </span>
        </Row>
        {view && <p className="hint" data-testid="jira-card-why">{view.backend.why}</p>}
      </CardState>
      <Row label="Backend" hint="Auto takes the first that is available: an MCP server, then acli, then KAgent's own client.">
        <Select aria-label="Jira backend" value={backend} onChange={(e) => setBackend(e.target.value)}>
          <option value="auto">Auto</option>
          <option value="mcp">MCP server</option>
          <option value="acli">acli</option>
          <option value="rest">KAgent's own client (REST)</option>
        </Select>
      </Row>
      <Row label="Kind" hint="Jira Cloud, or Server and Data Center.">
        <Select aria-label="Jira kind" value={kind} onChange={(e) => setKind(e.target.value)}>
          <option value="cloud">Cloud</option>
          <option value="server">Server / Data Center</option>
        </Select>
      </Row>
      <Field label="Address" hint="https://your-site.atlassian.net. https only; the credential is sent to this address and no other.">
        <input aria-label="Jira address" value={address} spellCheck={false} onChange={(e) => setAddress(e.target.value)} />
      </Field>
      {kind === "cloud" && (
        <Field label="Email" hint="The account's email (Cloud logs in with email and API token).">
          <input aria-label="Jira email" value={email} spellCheck={false} onChange={(e) => setEmail(e.target.value)} />
        </Field>
      )}
      <Field label="MCP server" hint="The name of an Atlassian server in Settings, MCP servers (only for the MCP backend).">
        <input aria-label="Jira MCP server" value={mcp} spellCheck={false} onChange={(e) => setMcp(e.target.value)} />
      </Field>
      <Row label="This address is on my network" hint="Needed for a Jira on this machine or a local network.">
        <Toggle title="Jira on my network" checked={local} onChange={setLocal} />
      </Row>
      <div className="row">
        <button className="primary" disabled={!dirty || busy} onClick={() => void save("tracker", { jira: { backend, kind, address: address.trim(), email: email.trim(), mcpServer: mcp.trim(), allowLocal: local } }).then(load.reload)}>
          Save Jira settings
        </button>
      </div>
      <Field label={kind === "cloud" ? "API token" : "Personal access token"} hint={view?.hasCredential ? "A credential is stored for this address. Enter a new one to replace it." : "None is stored for this address."}>
        <input aria-label="Jira credential" type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} />
      </Field>
      <div className="row">
        <button
          className="primary"
          data-testid="jira-set-credential"
          disabled={!token.trim() || busy}
          onClick={() => {
            const t = token;
            setToken("");
            run(api.put("/api/time/jira/credential", { token: t }));
          }}
        >
          Set credential
        </button>
        <button data-testid="jira-clear-credential" disabled={!view?.hasCredential || busy} onClick={() => run(api.del("/api/time/jira/credential"))}>
          Clear credential
        </button>
        <button data-testid="jira-test" disabled={busy || !chosen} onClick={test} title="Asks Jira who you are, and nothing else">
          Test
        </button>
        {testNote && <span className={testNote.ok ? "" : "ui-inline-bad"} data-testid="jira-test-result">{testNote.text}</span>}
      </div>
    </GroupCard>
  );
}

export function WorklogFiles() {
  const cfg = useStore().state?.settings?.tracker?.worklog ?? {};
  const { save } = useSettingPatch();
  const [folder, setFolder, dirty] = useDraft(cfg.folder ?? "");
  const ok = folder.trim() === "" || folder.trim().startsWith("/") || folder.trim().startsWith("~/");
  return (
    <GroupCard title="Work log files" description="Where the day files live: <folder>/<Month>/DATE.json, the format your own tools use. The Time view reads and writes the planned rows there.">
      <Field label="Folder" hint="An absolute path or one that starts with ~/. Empty: not set.">
        <input aria-label="Work log folder" value={folder} spellCheck={false} onChange={(e) => setFolder(e.target.value)} />
      </Field>
      <div className="row">
        <button className="primary" disabled={!dirty || !ok} onClick={() => void save("tracker", { worklog: { folder: folder.trim() } })}>
          Save folder
        </button>
        {!ok && <span className="ui-inline-bad">An absolute path, or one starting with ~/.</span>}
      </div>
    </GroupCard>
  );
}

export default function JiraCards() {
  return (
    <>
      <Jira />
      <WorklogFiles />
    </>
  );
}
