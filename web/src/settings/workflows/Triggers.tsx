// Settings -> Workflows -> Triggers (triggers.md section 8): what starts a workflow when something happened, the events that started
// nothing with the reason, and what was claimed but never started. An event's text is shown as text.
import { useCallback, useEffect, useState } from "react";
import { setPlace, setView, useStore } from "../../store";
import { Badge, Confirm, GroupCard, Toggle } from "../ui";
import { moment, type Decision } from "../../views/tasks/api";
import Decisions from "../../views/tasks/Decisions";
import EventText from "./EventText";
import TriggerForm from "./TriggerForm";
import { triggersApi, type Trigger, type TriggerBody, type TriggerList } from "./triggersApi";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

function OpenRun({ run }: { run: string }) {
  return (
    <button
      type="button"
      className="link"
      onClick={() => {
        setView("runs");
        setPlace(run);
      }}
    >
      Open {run}
    </button>
  );
}

interface RowProps {
  trigger: Trigger;
  busy: boolean;
  /** Bumps when the list was read again. */
  round: number;
  act: (what: () => Promise<unknown>, done: string) => Promise<boolean>;
  onEdit: () => void;
  onDelete: () => void;
}

function TriggerRow({ trigger: t, busy, round, act, onEdit, onDelete }: RowProps) {
  const [decisions, setDecisions] = useState<Decision[]>([]);
  useEffect(() => {
    let open = true;
    triggersApi.decisions(t.id).then(
      (d) => {
        if (open) setDecisions(d.decisions);
      },
      () => {},
    );
    return () => {
      open = false;
    };
  }, [t.id, round]);
  return (
    <li className="wf-trigger" data-trigger={t.name}>
      <div className="row wf-trigger-head">
        <strong>{t.name}</strong>
        <Badge tone={t.enabled ? "ok" : "neutral"}>{t.enabled ? "on" : "off"}</Badge>
        <Toggle checked={t.enabled} disabled={busy} label={`Switch ${t.name}`} onChange={(enabled) => void act(() => triggersApi.update(t.id, { enabled }), enabled ? "Trigger on" : "Trigger off")} />
      </div>
      <p className="hint">
        When {t.sourceText}, start {t.workflow} in {t.project}.
      </p>
      <p className="hint">
        Last start: {t.lastStart ? moment(t.lastStart.at) : "never"} {t.lastStart && <OpenRun run={t.lastStart.run} />}
        {t.poll?.at && ` GitHub read ${moment(t.poll.at)}.`}
        {t.queued && ` One event waits for the last run to end (${t.queued.key}).`}
      </p>
      {t.poll?.problem && (
        <p className="sb-error" role="status" data-error="poll">
          {t.poll.problem}
        </p>
      )}
      {(t.definitionChanged || t.workflowProblem) && (
        <p className="sb-error" role="alert" data-error="definition">
          It starts nothing: {t.workflowProblem ?? `${t.workflow} changed since you approved it. Read it, then open this trigger and save it again.`}
        </p>
      )}
      {t.mismatch && (
        <div className="sb-error" role="alert" data-error="mismatch">
          An event came again with other contents and was refused ({moment(t.mismatch.at)}): {t.mismatch.key}{" "}
          <button type="button" disabled={busy} onClick={() => void act(() => triggersApi.dismiss(t.id), "Dismissed")}>
            Dismiss
          </button>
        </div>
      )}
      {t.unstarted.length > 0 && (
        <div aria-label="Claimed, never started">
          <div className="hint">Claimed, never started</div>
          <ul className="wf-trigger-unstarted">
            {t.unstarted.map((r) => (
              <li key={r.hash}>
                <span>
                  {moment(r.at)}: {r.state === "refused" ? `refused, ${r.reason ?? "no reason"}` : "KAgent stopped before its run started"}
                </span>
                <EventText event={r.event} />
                <button type="button" disabled={busy} onClick={() => void act(() => triggersApi.startNow(t.id, r.hash), "Run started")}>
                  Start now
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
      <Decisions list={decisions} title="Events that did not start a run" />
      <div className="row">
        <button type="button" disabled={busy} onClick={onEdit}>
          Change
        </button>
        <button type="button" className="danger" disabled={busy} onClick={onDelete}>
          Delete
        </button>
      </div>
    </li>
  );
}

export default function Triggers({ onChanged }: { onChanged: (message: string) => void }) {
  const { runsTick } = useStore();
  const [list, setList] = useState<TriggerList | null>(null);
  const [round, setRound] = useState(0);
  const [form, setForm] = useState<Trigger | "new" | null>(null);
  const [gone, setGone] = useState<Trigger | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const read = useCallback(async () => {
    try {
      setList(await triggersApi.list());
      setRound((n) => n + 1);
    } catch (e) {
      setError(why(e));
    }
  }, []);
  useEffect(() => {
    void read();
  }, [read, runsTick]);

  const act = async (what: () => Promise<unknown>, done: string): Promise<boolean> => {
    setBusy(true);
    setError("");
    try {
      await what();
      onChanged(done);
      return true;
    } catch (e) {
      setError(why(e));
      return false;
    } finally {
      setBusy(false);
      await read();
    }
  };
  const save = async (body: TriggerBody) => {
    const ok = await act(() => (form === "new" || !form ? triggersApi.create(body) : triggersApi.update(form.id, body)), form === "new" ? "Trigger made. It is off: switch it on when you want it." : "Trigger saved");
    if (ok) setForm(null);
  };

  return (
    <section className="wf-triggers" aria-label="Triggers">
      <GroupCard title="Triggers" description="Start a workflow when another run ended or a pull request changed on GitHub. A new trigger is off. The same event never starts two runs.">
        {list?.problem && (
          <p className="sb-error" role="alert" data-error="file">
            {list.problem}
          </p>
        )}
        {list && list.triggers.length === 0 && !form && <p className="hint">No trigger yet.</p>}
        <ul className="wf-trigger-list">
          {list?.triggers.map((t) => (
            <TriggerRow key={t.id} trigger={t} busy={busy} round={round} act={act} onEdit={() => setForm(t)} onDelete={() => setGone(t)} />
          ))}
        </ul>
        {error && (
          <p className="sb-error" role="alert" data-error="triggers">
            {error}
          </p>
        )}
        {form && list ? (
          <TriggerForm key={form === "new" ? "new" : form.id} trigger={form === "new" ? undefined : form} workflows={list.workflows} busy={busy} onSave={(b) => void save(b)} onCancel={() => setForm(null)} />
        ) : (
          <button type="button" disabled={!list || !!list.problem} onClick={() => setForm("new")}>
            New trigger
          </button>
        )}
      </GroupCard>
      {gone && (
        <Confirm
          title={`Delete ${gone.name}?`}
          body="Its receipts and the list of its events go with it. Runs that it started go on."
          confirmLabel="Delete"
          danger
          onCancel={() => setGone(null)}
          onConfirm={() => {
            setGone(null);
            void act(() => triggersApi.remove(gone.id), "Trigger deleted");
          }}
        />
      )}
    </section>
  );
}
