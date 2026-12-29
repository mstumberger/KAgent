// Settings -> Tools and permissions -> Permissions, Allowed commands (allow-list.md section 8): the owner's list of shell commands that run without a
// card, from the chat and by voice. Each entry in words, when and how it was added, how often it ran; add, edit, remove;
// try a command; the old Always rules that were not carried over, with the reason.
import { useCallback, useEffect, useState } from "react";
import { ApiError } from "../../api";
import { Badge, Confirm, GroupCard } from "../ui";
import { when } from "../agents/format";
import { EntryForm } from "./EntryForm";
import { allowApi, SOURCE, type AllowEntry, type AllowView, type CheckResult, type EntryInput } from "./api";
import "./allow.css";

const reason = (e: unknown) => (e instanceof ApiError || e instanceof Error ? e.message : String(e));
const EMPTY: EntryInput = { program: "", args: [], rest: null, note: "" };
const inputOf = (e: AllowEntry): EntryInput => ({ program: e.program, args: e.args, rest: e.rest ?? null, note: e.note });

function Uses({ e }: { e: AllowEntry }) {
  const times = e.uses === 1 ? "once" : `${e.uses} times`;
  return (
    <span className="hint">
      {SOURCE[e.source]}, {when(e.addedAt)}. {e.uses === 0 ? "Not used yet." : `Used ${times}, last ${when(e.lastUsed)}.`}
      {e.note && ` ${e.note}`}
    </span>
  );
}

function Try() {
  const [command, setCommand] = useState("");
  const [result, setResult] = useState<CheckResult | null>(null);
  return (
    <form
      className="al-try"
      onSubmit={(ev) => {
        ev.preventDefault();
        if (command.trim()) void allowApi.check(command).then(setResult, (e) => setResult({ entry: null, reason: reason(e) }));
      }}
    >
      <input aria-label="Try a command" value={command} placeholder="git status" onChange={(e) => setCommand(e.target.value)} />
      <button type="submit" disabled={!command.trim()}>
        Try
      </button>
      {result && (
        <span className={result.entry ? "al-match" : "hint"} role="status">
          {result.entry ? `Runs without a card: ${result.reason}.` : `Asks as before: ${result.reason}.`}
        </span>
      )}
    </form>
  );
}

export function AllowListCard({ report }: { report: (text: string, failed?: boolean) => void }) {
  const [view, setView] = useState<AllowView | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [removing, setRemoving] = useState<AllowEntry | null>(null);
  const read = useCallback(() => {
    void allowApi.view().then(setView, () => {});
  }, []);
  useEffect(() => {
    read();
  }, [read]);

  const save = async (id: string | null, e: EntryInput): Promise<string | null> => {
    try {
      const saved = id ? await allowApi.edit(id, e) : await allowApi.add(e);
      report(`Saved the allowed command ${saved.id}`);
      setEditing(null);
      read();
      return null;
    } catch (err) {
      return reason(err);
    }
  };
  const remove = async (e: AllowEntry) => {
    setRemoving(null);
    try {
      await allowApi.remove(e.id);
      report(`Removed ${e.id}`);
      read();
    } catch (err) {
      report(`Not removed: ${reason(err)}`, true);
    }
  };

  const entries = view?.entries ?? [];
  return (
    <GroupCard
      title="Allowed commands"
      description="Shell commands that run without a card, from the chat and by voice: one program with fixed arguments, nothing more. Root, shells, interpreters and destructive commands are never allowed; read-only mode still refuses. Only you change this list."
    >
      {entries.length === 0 ? (
        <p className="hint">No allowed commands.</p>
      ) : (
        <ul className="al-list" aria-label="Allowed commands">
          {entries.map((e) => (
            <li key={e.id} className="al-entry" data-entry={e.id}>
              {editing === e.id ? (
                <EntryForm start={inputOf(e)} onSave={(x) => save(e.id, x)} onCancel={() => setEditing(null)} />
              ) : (
                <div className="al-head">
                  <span className="al-text">
                    <code className="al-words">{e.words}</code>
                    <Uses e={e} />
                    {!e.active && (
                      <span className="al-refused">
                        <Badge tone="bad">never matches</Badge> {e.refused}
                      </span>
                    )}
                  </span>
                  <span className="row">
                    <button type="button" onClick={() => setEditing(e.id)}>
                      Edit
                    </button>
                    <button type="button" className="danger" onClick={() => setRemoving(e)}>
                      Remove
                    </button>
                  </span>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      {editing === "new" ? (
        <EntryForm start={EMPTY} onSave={(x) => save(null, x)} onCancel={() => setEditing(null)} />
      ) : (
        <div className="row">
          <button type="button" className="primary" onClick={() => setEditing("new")}>
            Add a command
          </button>
        </div>
      )}
      <Try />
      {view && view.notCarried.length > 0 && (
        <div className="al-not-carried">
          <strong>Not carried over</strong>
          <span className="hint">Always rules of the shell tool from before the list ({when(view.migratedAt)}). They allow nothing any more; add a command above if you still want it.</span>
          <ul aria-label="Not carried over">
            {view.notCarried.map((n) => (
              <li key={`${n.tool}:${n.prefix}`}>
                <code>{n.prefix}</code> <span className="hint">{n.reason}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
      {removing && (
        <Confirm
          title={`Remove ${removing.id}?`}
          body={`${removing.words}: the next call of it asks again.`}
          confirmLabel="Remove"
          danger
          onConfirm={() => void remove(removing)}
          onCancel={() => setRemoving(null)}
        />
      )}
    </GroupCard>
  );
}
