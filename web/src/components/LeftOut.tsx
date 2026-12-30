// Leaving a thing out of this conversation and putting it back, in the context card (context.md sections 3 and 10): the row's button,
// its confirm, the count line and "Left out by you". Only the owner's press on the confirm sends; the daemon enforces the rest.
import { createContext, useContext, useState, type ReactNode } from "react";
import { api } from "../api";
import { markNextRequest, readContext, tokenText, useAppliesNext, type ContextUsage, type Leave, type LeftOutEntry } from "../contextUsage";
import { groupName } from "../settings/groups";

/** The list of `contextOff` each kind goes into. */
const LISTS = { toolGroup: "toolGroups", mcpServer: "mcpServers", tool: "tools", skill: "skills", memory: "memories" } as const;
type Off = Partial<Record<(typeof LISTS)[keyof typeof LISTS], string[]>>;

/** Send the whole new list: the saved one, read just before, with `leave` added or taken out. */
async function change(sessionId: string, leave: Leave, out: boolean) {
  const path = `/api/sessions/${encodeURIComponent(sessionId)}/context/off`;
  const now = await api.get<Off>(path);
  const list = LISTS[leave.kind];
  const names = (now[list] ?? []).filter((n) => n !== leave.name);
  await api.put(path, { ...now, [list]: out ? [...names, leave.name] : names });
}

export interface LeaveActions {
  running: boolean;
  sending: boolean;
  /** The tokens the next request costs as new input. */
  used: number;
  /** The row that asks to be confirmed. */
  asked: string | null;
  ask: (row: string | null) => void;
  send: (leave: Leave, out: boolean) => void;
}

const Actions = createContext<LeaveActions | null>(null);
export const LeaveProvider = Actions.Provider;

/** What a card needs for it. `reload` reads the detail again. */
export function useLeaveActions(view: ContextUsage, running: boolean, reload: () => void) {
  const [asked, ask] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState("");
  const applies = useAppliesNext(view.sessionId);
  const send = async (leave: Leave, out: boolean) => {
    setSending(true);
    setError("");
    try {
      await change(view.sessionId, leave, out);
      markNextRequest(view.sessionId);
      await readContext(view.sessionId);
      reload();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      ask(null);
      setSending(false);
    }
  };
  const actions: LeaveActions = { running, sending, used: view.used, asked, ask, send: (leave, out) => void send(leave, out) };
  return { actions, applies, error };
}

const WAIT = "Wait for the turn to end";

function Ask({ row, word, label }: { row: string; word: string; label: string }) {
  const actions = useContext(Actions);
  if (!actions) return null;
  return (
    <button
      type="button"
      className="cx-leave"
      aria-label={`${word}: ${label}`}
      disabled={actions.running}
      title={actions.running ? WAIT : undefined}
      onClick={() => actions.ask(row)}
    >
      {word}
    </button>
  );
}

function Confirm({ leave, out, indent, label }: { leave: Leave; out: boolean; indent: number; label: string }) {
  const actions = useContext(Actions);
  if (!actions) return null;
  const word = out ? "Leave out" : "Put back";
  return (
    <div className="cx-confirm" role="group" aria-label={`${word}: ${label}`} style={{ paddingLeft: indent }}>
      <span>
        {out ? `Leave "${label}" out of this conversation?` : `Put "${label}" back into this conversation?`} The next request is sent without the prompt cache (about{" "}
        {tokenText(actions.used)} tokens as new input).
      </span>
      <span className="cx-confirm-buttons">
        <button type="button" data-confirm disabled={actions.running || actions.sending} title={actions.running ? WAIT : undefined} onClick={() => actions.send(leave, out)}>
          {word}
        </button>
        <button type="button" data-cancel autoFocus disabled={actions.sending} onClick={() => actions.ask(null)}>
          Cancel
        </button>
      </span>
    </div>
  );
}

/** A row of the card that can be left out: with its button, or as the confirm in its place. Any other row is drawn as it is. */
export function Leavable({ leave, row, label, indent, children }: { leave?: Leave; row: string; label: string; indent: number; children: ReactNode }) {
  const actions = useContext(Actions);
  if (!leave || !actions) return children;
  if (actions.asked === row) return <Confirm leave={leave} out indent={indent} label={label} />;
  return (
    <div className="cx-leavable" data-leave={`${leave.kind}:${leave.name}`}>
      {children}
      <Ask row={row} word="Leave out" label={label} />
    </div>
  );
}

/** The name of an entry as the rows under Tools show it: a group and a server by `groupName`, the rest as the daemon names it. */
function entryName(e: LeftOutEntry): string {
  if (e.kind === "toolGroup") return groupName(e.name, e.label);
  return e.kind === "mcpServer" ? groupName(`mcp__${e.name}`) : e.label;
}

/** "Left out by you": what is no longer in the request, each with "Put back". */
export function LeftOutBlock({ entries }: { entries: LeftOutEntry[] }) {
  const actions = useContext(Actions);
  return (
    <section data-unsent="leftOut">
      <div className="cx-note">Left out by you</div>
      {entries.map((e) => {
        const row = `leftOut/${e.kind}/${e.name}`;
        return actions?.asked === row ? (
          <Confirm key={row} leave={e} out={false} indent={0} label={entryName(e)} />
        ) : (
          <div key={row} className="cx-line cx-item cx-leftout" data-leftout={`${e.kind}:${e.name}`}>
            <span className="cx-iname">{entryName(e)}</span>
            <span className="cx-note">{KINDS[e.kind]}</span>
            <Ask row={row} word="Put back" label={entryName(e)} />
          </div>
        );
      })}
    </section>
  );
}

const KINDS = { toolGroup: "tool group", mcpServer: "server", tool: "tool", skill: "skill", memory: "memory" } as const;
