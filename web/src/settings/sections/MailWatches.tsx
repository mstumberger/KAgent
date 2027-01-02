// Settings -> Watching -> Mailboxes (mail-watch.md section 10): the watches, each with its warnings, its form, the password (write only),
// Check, on and off, and below it what was not read, what was claimed and never read, and what failed, with Read now.
import { useCallback, useEffect, useState } from "react";
import { api, ApiError } from "../../api";
import { events } from "../../events";
import { list as listModels, type PickerModel } from "../../picker";
import { emptyForm, formOf, notReady, type Checked, type Decision, type WatchForm as Form, type WatchView } from "../mailwatch/api";
import SecretField from "../form/SecretField";
import WatchForm from "../mailwatch/WatchForm";
import type { SectionProps } from "../registry";
import { EmptyState, GroupCard, SectionPage } from "../ui";
import "../mailwatch/mailwatch.css";

const words = (e: unknown, fallback: string) => (e instanceof ApiError ? e.message : fallback);
const when = (at: string) => new Date(at).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

export default function MailWatches({ title, description }: SectionProps) {
  const [watches, setWatches] = useState<WatchView[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [models, setModels] = useState<PickerModel[]>([]);
  const [open, setOpen] = useState<string | null>(null);
  const [error, setError] = useState("");
  /** The watch whose Delete was pressed last: the one "Delete the watch anyway" is about. */
  const [stuck, setStuck] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(async () => {
    try {
      const got = await api.get<{ watches: WatchView[]; problem: string | null }>("/api/mail-watches");
      setWatches(got.watches);
      setProblem(got.problem);
    } catch (e) {
      setError(words(e, "The watches could not be read."));
    }
  }, []);
  useEffect(() => {
    void load();
    void listModels().then((m) => setModels((m ?? []).filter((x) => !x.route && !x.locked)));
    return events.on((ev) => {
      if (ev.type === "mailWatchChanged" || ev.type === "mailRead") void load();
    });
  }, [load]);
  /** One change of the owner's, then the list again; the daemon's own words on a refusal. */
  const run = async (call: () => Promise<unknown>, fallback: string) => {
    setBusy(true);
    setError("");
    try {
      await call();
      return true;
    } catch (e) {
      setError(words(e, fallback));
      return false;
    } finally {
      setBusy(false);
      void load();
    }
  };
  const create = async (form: Form) => {
    if (await run(() => api.post("/api/mail-watches", form), "The watch could not be added.")) setOpen(null);
  };
  return (
    <SectionPage title={title} description={description}>
      {problem && (
        <div className="password-wrong" role="alert">
          The file of the watches cannot be used, so no watch runs: {problem}
        </div>
      )}
      {error && (
        <div className="password-wrong" role="alert" data-testid="mw-error">
          {error}
          {/* The daemon's words when the keyring did not let the password go: the owner's way out when it is gone for good. */}
          {stuck && error.includes("the password could not be cleared") && (
            <div className="row">
              <button type="button" className="danger" disabled={busy} data-testid="mw-delete-anyway" onClick={() => void run(() => api.del(`/api/mail-watches/${encodeURIComponent(stuck)}?leavePassword=true`), "The watch could not be deleted.")}>
                Delete the watch anyway
              </button>
              <span className="hint">Its password may stay in the keyring: remove the entry "mail-watch" there yourself.</span>
            </div>
          )}
        </div>
      )}
      {watches !== null && watches.length === 0 && open !== "new" && <EmptyState title="No mailbox is watched" hint="A watch reads new mail of the senders you name, when your own mail server says the sender is proven, and tells you what it says. It only reads." />}
      {(watches ?? []).map((w) => (
        <Watch key={w.id} watch={w} models={models} busy={busy} open={open === w.id} onOpen={(on) => setOpen(on ? w.id : null)} onDelete={() => setStuck(w.id)} run={run} />
      ))}
      {open === "new" ? (
        <WatchForm initial={emptyForm()} models={models} busy={busy} isNew onSave={(f) => void create(f)} onCancel={() => setOpen(null)} />
      ) : (
        <div className="row">
          <button className="primary" disabled={busy || !!problem || (watches?.length ?? 0) >= 5} onClick={() => setOpen("new")}>
            Watch a mailbox
          </button>
        </div>
      )}
    </SectionPage>
  );
}

type Run = (call: () => Promise<unknown>, fallback: string) => Promise<boolean>;

function Watch({ watch: w, models, busy, open, onOpen, onDelete, run }: { watch: WatchView; models: PickerModel[]; busy: boolean; open: boolean; onOpen: (on: boolean) => void; onDelete: () => void; run: Run }) {
  const [checked, setChecked] = useState<Checked | null>(null);
  const [decisions, setDecisions] = useState<Decision[]>([]);
  const path = `/api/mail-watches/${encodeURIComponent(w.id)}`;
  useEffect(() => {
    if (!open) return;
    void api.get<{ decisions: Decision[] }>(`${path}/decisions`).then((d) => setDecisions(d.decisions), () => setDecisions([]));
  }, [open, path, w.receipts.length]);
  const why = notReady(w);
  const waiting = w.receipts.filter((r) => r.state !== "read");
  const lastRead = w.receipts.find((r) => r.state === "read");
  return (
    <GroupCard id={`mw-${w.id}`}>
      <div className="mw-head" data-testid={`mw-${w.name}`}>
        <div className="mw-name">
          <b>{w.name}</b> <span className="hint">{w.account.user}</span>
        </div>
        <span className={`mw-state${w.enabled ? " on" : ""}`}>{w.enabled ? "On" : "Off"}</span>
        <button type="button" disabled={busy || (!w.enabled && !!why)} title={!w.enabled ? why : undefined} onClick={() => void run(() => api.put(`${path}/enabled`, w.enabled ? { enabled: false } : { enabled: true, revision: w.revision }), "The watch could not be switched.")}>
          {w.enabled ? "Switch off" : "Switch on"}
        </button>
        <button type="button" onClick={() => onOpen(!open)} aria-expanded={open}>
          {open ? "Close" : "Open"}
        </button>
      </div>
      <div className="hint">{lastRead ? `Last message read ${when(lastRead.at)}.` : "No message read yet."}</div>
      {!w.enabled && why && <div className="hint">{why}</div>}
      {w.problem && (
        <div className="password-wrong" role="alert">
          {w.problem}
        </div>
      )}
      {w.passwordRefused && (
        <div className="password-wrong" role="alert">
          The mail server refused the password several times. The watch waits: store the password again.
        </div>
      )}
      {w.mismatch && (
        <div className="password-wrong" role="alert">
          A message arrived twice under one id with different content. Neither copy was read again.{" "}
          <button type="button" disabled={busy} onClick={() => void run(() => api.post(`${path}/mismatch/dismiss`), "The warning could not be dismissed.")}>
            Dismiss
          </button>
        </div>
      )}
      {open && (
        <div className="mw-body">
          <div className="mw-password">
            <span>Password {w.hasPassword ? "(one is stored; it is never shown)" : "(none stored)"}</span>
            <SecretField what="password" stored={w.hasPassword} ariaLabel="Password of the mailbox" onSave={(password) => run(() => api.put(`${path}/password`, { password }), "The password could not be stored.")} />
            <button type="button" disabled={busy || !w.hasPassword} onClick={() => void run(async () => setChecked(await api.post<Checked>(`${path}/check`)), "The check could not run.")}>
              Check
            </button>
          </div>
          {checked && (
            <div className={checked.passed ? "hint" : "password-wrong"} role="status" data-testid="mw-check">
              {checked.passed ? "Check passed." : "Check did not pass."} {checked.connected ? "Logged in." : (checked.reason ?? "No connection.")} {checked.connected && !checked.passed && checked.reason ? `${checked.reason} ` : ""}
              {checked.connected && (checked.idle ? "The server tells of new mail by itself." : "The server is asked at the interval.")}{" "}
              {checked.connected && `The newest message carries ${checked.headers} proof ${checked.headers === 1 ? "line" : "lines"} of your server${checked.dmarc ? `, dmarc=${checked.dmarc}` : ""}.`}
            </div>
          )}
          <WatchForm key={JSON.stringify(formOf(w))} initial={formOf(w)} models={models} busy={busy} isNew={false} onSave={(f) => void run(() => api.put(path, f), "The watch could not be saved.")} />
          <h4>Claimed, never read, and failed</h4>
          {waiting.length === 0 && <div className="hint">None.</div>}
          <ul className="mw-list">
            {waiting.map((r) => (
              <li key={r.hash}>
                <span>
                  {when(r.at)}: {r.state === "claimed" ? "claimed, never read" : "failed"}
                  {r.reason ? ` (${r.reason})` : ""}
                </span>
                <button type="button" disabled={busy || !!r.reading} onClick={() => void run(() => api.post(`${path}/receipts/${encodeURIComponent(r.hash)}/read`), "The message could not be read.")}>
                  {r.reading ? "Being read..." : "Read now"}
                </button>
              </li>
            ))}
          </ul>
          <h4>Messages that were not read</h4>
          {decisions.length === 0 && <div className="hint">None.</div>}
          <ul className="mw-list">
            {decisions.slice(-50).map((d, i) => (
              <li key={`${d.at}-${i}`}>
                <span>
                  {when(d.at)}: {d.decision.replace(/_/g, " ")}
                  {d.reason ? ` (${d.reason})` : ""}
                  {d.count && d.count > 1 ? `, ${d.count} times` : ""}
                </span>
              </li>
            ))}
          </ul>
          <div className="row">
            <button type="button" className="danger" disabled={busy} onClick={() => (onDelete(), void run(() => api.del(path), "The watch could not be deleted."))}>
              Delete the watch and its password
            </button>
          </div>
        </div>
      )}
    </GroupCard>
  );
}
