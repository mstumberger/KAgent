// One topic memory (memory.md section 7): what it says and where it lives, and what the
// owner can do with it: change it (it becomes the owner's), forget it (it stays, marked,
// and is no longer recalled), delete its file. Edit shows the form instead.
import { Fragment, useState } from "react";
import type { MemoryDraft, MemoryView } from "./client";
import { memoryApi } from "./client";
import MemoryEditor from "./MemoryEditor";
import { LINK_RE, ORIGIN_LABEL, TYPE_LABEL, isCandidate, projectName, state } from "./shared";
import { ago } from "../skills/shared";
import { Badge, Confirm } from "../ui";

interface Props {
  /** As the list read it, with its content. */
  memory: MemoryView;
  /** The list is read again after a write. */
  onChanged: () => void;
  /** A write answered with this memory: its row takes the answer at once. */
  onPatch: (memory: MemoryView) => void;
  report: (text: string, failed?: boolean) => void;
  /** The names of the memories there are: a `[[name]]` in the body of one of them is a link, any other stays text. */
  known?: string[];
  /** A link was followed. */
  onLink?: (name: string) => void;
}

/** The body with each `[[name]]` of a known memory as a link (memory.md section 13.2). The text is shown as text, never as markup. */
function Body({ text, known, onLink }: { text: string; known: string[]; onLink?: (name: string) => void }) {
  const parts: (string | { name: string })[] = [];
  let last = 0;
  for (const m of text.matchAll(LINK_RE)) {
    const at = m.index ?? 0;
    if (at > last) parts.push(text.slice(last, at));
    parts.push(known.includes(m[1]) && onLink ? { name: m[1] } : m[0]);
    last = at + m[0].length;
  }
  if (last < text.length) parts.push(text.slice(last));
  return (
    <>
      {parts.map((p, i) =>
        typeof p === "string" ? (
          <Fragment key={i}>{p}</Fragment>
        ) : (
          <button key={i} type="button" className="mem-link" data-link={p.name} onClick={() => onLink?.(p.name)}>
            {`[[${p.name}]]`}
          </button>
        ),
      )}
    </>
  );
}

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function MemoryDetail({ memory, onChanged, onPatch, report, known = [], onLink }: Props) {
  const [editing, setEditing] = useState(false);
  const [confirm, setConfirm] = useState<"forget" | "delete" | null>(null);
  const [busy, setBusy] = useState(false);
  const [serverError, setServerError] = useState<string | undefined>();
  const gone = state(memory);
  const updated = ago(memory.updatedAt);

  /** Run something on the memory, say how it went in the header, read the list again. */
  const run = async (label: string, fn: () => Promise<string>) => {
    setBusy(true);
    try {
      report(await fn());
    } catch (e) {
      report(`${label} failed: ${why(e)}`, true);
    } finally {
      setBusy(false);
      setConfirm(null);
      onChanged();
    }
  };

  const save = async (draft: MemoryDraft) => {
    setServerError(undefined);
    try {
      const saved = await memoryApi.update(memory.name, { description: draft.description, type: draft.type, content: draft.content, expect: memory.contentHash });
      onPatch(saved);
      setEditing(false);
      report(`Saved ${saved.name}`);
    } catch (e) {
      setServerError(why(e));
    }
    onChanged();
  };

  // Forget of a page captured from the browser that waits is a rejection: the daemon deletes it (memory.md section 11).
  const rejects = memory.source === "capture" && !memory.reviewed;
  const forget = () =>
    run("Forget", async () => {
      const forgotten = await memoryApi.forget(memory.name);
      if (rejects) return `Rejected ${forgotten.name}: the captured page is deleted`;
      onPatch(forgotten);
      return `Forgot ${forgotten.name}: no longer recalled, its file stays`;
    });

  const remove = () =>
    run("Delete", async () => {
      await memoryApi.remove(memory.name);
      return `Deleted ${memory.name}`;
    });

  if (editing) {
    return (
      <MemoryEditor
        editing
        busy={busy}
        existing={[]}
        serverError={serverError}
        initial={{ name: memory.name, description: memory.description, type: memory.type, content: memory.content ?? "" }}
        onSave={save}
        onCancel={() => {
          setEditing(false);
          setServerError(undefined);
        }}
      />
    );
  }

  return (
    <div className="mem-detail">
      <div className="mem-detail-head">
        <div className="mem-title">
          <h3>{memory.name}</h3>
          <Badge tone="neutral">{TYPE_LABEL[memory.type]}</Badge>
          <Badge tone={memory.source === "user" ? "neutral" : "accent"}>{memory.source === "agent" ? "agent" : memory.source === "capture" ? "browser" : memory.source === "import" ? "imported" : "mine"}</Badge>
          {gone === "replaced" && (
            <Badge tone="neutral">replaced</Badge>
          )}
          {gone === "forgotten" && (
            <Badge tone="neutral">forgotten</Badge>
          )}
        </div>
      </div>

      <div className="mem-facts">
        <div className="mem-fact">
          <span className="hint">Description</span>
          <span>{memory.description || "none: the first line of the content is used"}</span>
        </div>
        <div className="mem-fact">
          <span className="hint">Path</span>
          <code>{memory.path}</code>
        </div>
        <div className="mem-fact">
          <span className="hint">Written</span>
          <span>
            {memory.source === "agent" ? "by the agent" : memory.source === "capture" ? "captured from a page with the browser extension" : memory.source === "import" ? "imported from another agent's file" : "by you"}
            {memory.source === "agent" && !memory.reviewed ? ", not reviewed" : ""}
            {isCandidate(memory) ? ", not accepted: no model is given it until you accept it" : ""}
            {`; updated ${memory.updatedAt}`}
            {updated ? ` (${updated})` : ""}
          </span>
        </div>
        {memory.origin?.from === "browser" && (
          <div className="mem-fact" data-origin>
            <span className="hint">Captured from</span>
            <span>
              the web page <code>{memory.origin.path}</code>, {memory.origin.at.slice(0, 10)}
              {memory.reviewed ? ", accepted by you: models read it as a quote of the page, not as your words" : ": it waits for your review and no model is given it until you accept it"}
            </span>
          </div>
        )}
        {memory.origin && memory.origin.from !== "browser" && (
          <div className="mem-fact" data-origin>
            <span className="hint">Imported from</span>
            <span>
              {ORIGIN_LABEL[memory.origin.from] ?? memory.origin.from} file <code>{memory.origin.path}</code>, {memory.origin.hash.slice(0, 15)}, {memory.origin.at.slice(0, 10)}
              {memory.reviewed ? ", accepted by you" : ": it waits for your review and no model is given it until you accept it"}
            </span>
          </div>
        )}
        {memory.project && (
          <div className="mem-fact">
            <span className="hint">Project</span>
            <span className="mem-project" title={memory.project}>
              {projectName(memory.project)}: written in a conversation of this project, used only where its provider rule allows
            </span>
          </div>
        )}
        {!!memory.withheld && (
          <div className="mem-fact">
            <span className="hint">Withheld</span>
            <span className="mem-withheld">
              Kept out of {memory.withheld === 1 ? "1 conversation turn" : `${memory.withheld} conversation turns`} since KAgent started: their models are not ones its project's rule allows.
            </span>
          </div>
        )}
        {memory.notEmbedded && (
          <div className="mem-fact">
            <span className="hint">Search by meaning</span>
            <span className="mem-not-embedded">{memory.notEmbedded}</span>
          </div>
        )}
        {gone && (
          <div className="mem-fact">
            <span className="hint">Recall</span>
            <span>{gone === "replaced" ? `Out of recall: replaced by ${memory.supersededBy}.` : `Out of recall since ${memory.validUntil}.`}</span>
          </div>
        )}
      </div>

      {memory.content ? <div className="mem-text"><Body text={memory.content} known={known} onLink={onLink} /></div> : <p className="hint">The file has no text.</p>}

      <div className="mem-actions">
        {isCandidate(memory) && (
          <button
            className="primary"
            disabled={busy}
            title="It becomes your memory and is recalled from now on"
            onClick={() =>
              void run("Accept", async () => {
                onPatch(await memoryApi.update(memory.name, { reviewed: true, expect: memory.contentHash }));
                return `Accepted ${memory.name}`;
              })
            }
          >
            Accept
          </button>
        )}
        <button
          disabled={busy}
          onClick={() => {
            setServerError(undefined);
            setEditing(true);
          }}
        >
          Edit
        </button>
        <button disabled={busy || !!gone} title={gone ? "It is out of recall already" : rejects ? "Rejects the captured page: its file is deleted" : "It stays in the list, marked as forgotten, and is no longer recalled"} onClick={() => setConfirm("forget")}>
          Forget
        </button>
        <button className="danger" disabled={busy} onClick={() => setConfirm("delete")}>
          Delete file
        </button>
      </div>

      {confirm === "forget" && (
        <Confirm
          title={`Forget ${memory.name}?`}
          body={rejects ? "It was never given to a model. Forgetting a captured page that waits rejects it: its file is deleted." : "KAgent stops recalling it, and it leaves MEMORY.md. The file stays here: you can read it again, or delete it."}
          confirmLabel="Forget"
          onConfirm={() => void forget()}
          onCancel={() => setConfirm(null)}
        />
      )}
      {confirm === "delete" && (
        <Confirm
          title={`Delete ${memory.name}?`}
          body={`The file ${memory.path} is removed. This cannot be undone.`}
          confirmLabel="Delete"
          danger
          onConfirm={() => void remove()}
          onCancel={() => setConfirm(null)}
        />
      )}
    </div>
  );
}
