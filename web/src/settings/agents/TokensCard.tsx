// Settings -> Agents -> Agent tokens (agent-integration.md section 2): make a token (shown once), list them with what each may do and
// when it was used, change its groups, Revoke. A token locked after a flood, and the lock of wrong tokens, show here with Unlock
// (section 3.2).
import { useState } from "react";
import { Badge, Confirm, GroupCard } from "../ui";
import { when } from "./format";
import { agentsApi, TOKEN_FILE, type AgentLock, type AgentToken, type AgentsView, type MadeToken } from "./api";
import Select from "../Select";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

const EXPIRY = [
  { days: 0, label: "never" },
  { days: 30, label: "in 30 days" },
  { days: 90, label: "in 90 days" },
  { days: 365, label: "in a year" },
];

function words(list: string[] | null | undefined, fallback: string[]): string {
  const groups = list ?? fallback;
  return groups.length === 0 ? "nothing" : groups.join(", ");
}

/** The groups a token may read or propose in: check boxes over the groups that can be listed. */
function GroupEditor({ token, view, onDone, report }: { token: AgentToken; view: AgentsView; onDone: () => void; report: (text: string, failed?: boolean) => void }) {
  const [read, setRead] = useState<string[]>(token.allow.read ?? view.defaults.read);
  const [propose, setPropose] = useState<string[]>(token.allow.propose ?? view.defaults.propose);
  const flip = (list: string[], set: (l: string[]) => void, g: string) => set(list.includes(g) ? list.filter((x) => x !== g) : [...list, g]);
  const save = async (allow: { read: string[] | null; propose: string[] | null }) => {
    try {
      await agentsApi.allow(token.id, allow);
      report(`Saved what ${token.name} may do`);
      onDone();
    } catch (e) {
      report(`Not saved: ${reason(e)}`, true);
    }
  };
  const boxes = (label: string, list: string[], set: (l: string[]) => void) => (
    <fieldset className="ag-groups" aria-label={label}>
      <legend>{label}</legend>
      {view.eligible.map((g) => (
        <label key={g} className="ag-group">
          <input type="checkbox" checked={list.includes(g)} onChange={() => flip(list, set, g)} />
          {g}
        </label>
      ))}
    </fieldset>
  );
  return (
    <div className="ag-editor">
      {boxes("May call (read-only)", read, setRead)}
      {boxes("May propose (the owner decides each one)", propose, setPropose)}
      <div className="row">
        <button type="button" className="primary" onClick={() => void save({ read, propose })}>
          Save groups
        </button>
        <button type="button" onClick={() => void save({ read: null, propose: null })}>
          Use the defaults
        </button>
        <button type="button" onClick={onDone}>
          Close
        </button>
      </div>
    </div>
  );
}

const clock = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/** What a lock says: until when, and why. */
function lockText(l: AgentLock): string {
  return l.reason === "wrong"
    ? `Wrong agent tokens are refused until ${clock(l.until)}: too many came in a minute. Real agent tokens still work.`
    : `Locked until ${clock(l.until)}: it kept running into its limits.`;
}

function UnlockButton({ lock, reload, report }: { lock: AgentLock; reload: () => void; report: (text: string, failed?: boolean) => void }) {
  const unlock = async () => {
    try {
      await agentsApi.unlock(lock.tokenId);
      report(lock.reason === "wrong" ? "Wrong agent tokens are no longer refused" : `Unlocked ${lock.name}`);
      reload();
    } catch (e) {
      report(`Not unlocked: ${reason(e)}`, true);
    }
  };
  return (
    <button type="button" onClick={() => void unlock()}>
      Unlock
    </button>
  );
}

export function TokensCard({ view, reload, report }: { view: AgentsView | null; reload: () => void; report: (text: string, failed?: boolean) => void }) {
  const [name, setName] = useState("");
  const [days, setDays] = useState(0);
  const [made, setMade] = useState<MadeToken | null>(null);
  const [revoking, setRevoking] = useState<AgentToken | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [now] = useState(() => Date.now());

  const create = async () => {
    setWorking(true);
    try {
      const token = await agentsApi.create(name.trim(), days || null);
      setMade(token);
      setName("");
      reload();
    } catch (e) {
      report(`No token: ${reason(e)}`, true);
    } finally {
      setWorking(false);
    }
  };

  const revoke = async (token: AgentToken) => {
    setRevoking(null);
    try {
      await agentsApi.revoke(token.id);
      report(`Revoked ${token.name}`);
      reload();
    } catch (e) {
      report(`Revoke failed: ${reason(e)}`, true);
    }
  };

  const tokens = view?.tokens ?? [];
  const locks = view?.locks ?? [];
  const lockOf = (id: string) => locks.find((l) => l.tokenId === id);
  // The lock of wrong tokens, and of a token the list does not show (a research run's), stand above the list.
  const loose = locks.filter((l) => !tokens.some((t) => t.id === l.tokenId));
  return (
    <GroupCard title="Agent tokens" description="Another agent (Claude Code, Codex, Cursor...) gets a token of its own. It can read this machine and ask for a change; only you approve one, here, never through the agent. A token reaches nothing else of KAgent.">
      <form
        className="ag-make"
        onSubmit={(e) => {
          e.preventDefault();
          if (name.trim()) void create();
        }}
      >
        <label>
          <span className="hint">Name</span>
          <input aria-label="Token name" value={name} maxLength={40} placeholder="claude-code" onChange={(e) => setName(e.target.value)} />
        </label>
        <label>
          <span className="hint">Expires</span>
          <Select aria-label="Token expiry" value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {EXPIRY.map((x) => (
              <option key={x.days} value={x.days}>
                {x.label}
              </option>
            ))}
          </Select>
        </label>
        <button className="primary" type="submit" disabled={!name.trim() || working}>
          Make a token
        </button>
      </form>
      {made && (
        <div className="ag-new" role="status">
          <div>
            <strong>{made.name}</strong>: copy this token now. It is shown once and KAgent keeps only a hash of it.
          </div>
          <code className="ag-secret">{made.token}</code>
          <div className="hint">
            Save it for the agent: <code>install -m 600 /dev/null {TOKEN_FILE} &amp;&amp; echo '{made.token}' &gt; {TOKEN_FILE}</code> (create the folder first), or give it as <code>KAGENT_AGENT_TOKEN</code>. The MCP server
            reads the same file: <code>claude mcp add kagent -e KAGENT_AGENT_TOKEN_FILE={TOKEN_FILE} -- kagentd mcp</code>.
          </div>
          <div className="row">
            <button type="button" onClick={() => void navigator.clipboard?.writeText(made.token)}>
              Copy
            </button>
            <button type="button" onClick={() => setMade(null)}>
              I saved it
            </button>
          </div>
        </div>
      )}
      {loose.map((l) => (
        <div key={l.tokenId} className="ag-lock row" role="alert" data-lock={l.tokenId}>
          <span>
            <Badge tone="bad">locked</Badge> {l.reason === "wrong" ? "" : `${l.name}: `}
            {lockText(l)}
          </span>
          <UnlockButton lock={l} reload={reload} report={report} />
        </div>
      ))}
      {tokens.length === 0 ? (
        <p className="hint">No agent has a token.</p>
      ) : (
        <ul className="ag-tokens" aria-label="Agent tokens">
          {tokens.map((t) => {
            const lock = lockOf(t.id);
            return (
            <li key={t.id} className="ag-token" data-token={t.id}>
              <div className="ag-token-head">
                <span className="ag-token-text">
                  <span>
                    {t.name} {t.expiresAt && new Date(t.expiresAt).getTime() < now ? <Badge tone="bad">expired</Badge> : lock ? <Badge tone="bad">locked</Badge> : <Badge tone="ok">active</Badge>}
                  </span>
                  {lock && <span className="hint ag-locked">{lockText(lock)}</span>}
                  <span className="hint">
                    Made {when(t.createdAt)}. Last used {when(t.lastUsedAt)}. Expires {when(t.expiresAt, "never")}.
                  </span>
                  <span className="hint">
                    May call: {words(t.allow.read, view?.defaults.read ?? [])}. May propose: {words(t.allow.propose, view?.defaults.propose ?? [])}.
                    {t.allow.read == null && t.allow.propose == null ? " (the defaults)" : ""}
                  </span>
                </span>
                <span className="row">
                  {lock && <UnlockButton lock={lock} reload={reload} report={report} />}
                  <button type="button" onClick={() => setEditing(editing === t.id ? null : t.id)}>
                    Groups
                  </button>
                  <button type="button" className="danger" onClick={() => setRevoking(t)}>
                    Revoke
                  </button>
                </span>
              </div>
              {editing === t.id && view && (
                <GroupEditor
                  token={t}
                  view={view}
                  report={report}
                  onDone={() => {
                    setEditing(null);
                    reload();
                  }}
                />
              )}
            </li>
            );
          })}
        </ul>
      )}
      {revoking && (
        <Confirm
          title={`Revoke ${revoking.name}?`}
          body="Its token stops working at once and its waiting proposals are cancelled. The agent needs a new token to ask again."
          confirmLabel="Revoke"
          danger
          onConfirm={() => void revoke(revoking)}
          onCancel={() => setRevoking(null)}
        />
      )}
    </GroupCard>
  );
}
