// The "Workflow" chip of the composer and its chooser (flows.md section 1.2): what the conversation's next message starts a run of.
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { postWorkflow } from "../../sessionApi";
import { useStore } from "../../store";
import { changeMeta } from "../../storeReads";
import { useOverlay } from "../../router/overlays";
import { errorMessage, runsApi, type WorkflowInfo } from "../../views/runs/api";
import Icon from "../Icon";
import { notify } from "../toasts";
import "../popup.css";
import "./flows.css";

interface Row {
  name: string | null;
  label: string;
  hint: string;
}

const NONE: Row = { name: null, label: "None", hint: "Messages go to the chat as usual" };

export default function WorkflowMenu({ sessionId }: { sessionId: string | null }) {
  const s = useStore();
  const chosen = (sessionId ? s.metas[sessionId]?.workflow : null) ?? null;
  const [open, setOpenState] = useState(false);
  const [all, setAll] = useState<WorkflowInfo[] | null>(null);
  const [failed, setFailed] = useState("");
  const [query, setQuery] = useState("");
  const [cursor, setCursor] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const listId = useId();

  const setOpen = (next: boolean, refocus = false) => {
    setOpenState(next);
    if (next) {
      setQuery("");
      setCursor(0);
      setFailed("");
      runsApi.workflows().then(
        // The shipped ones first; the daemon's order within each group.
        (r) => setAll([...r.workflows].sort((a, b) => Number(b.shipped) - Number(a.shipped))),
        (e: unknown) => setFailed(errorMessage(e)),
      );
    }
    if (refocus) trigger.current?.focus();
  };
  useOverlay(open, () => setOpen(false));
  useEffect(() => {
    if (!open) return;
    const outside = (e: Event) => {
      if (!root.current?.contains(e.target as Node)) setOpenState(false);
    };
    document.addEventListener("mousedown", outside);
    return () => {
      document.removeEventListener("mousedown", outside);
    };
  }, [open]);

  const q = query.trim().toLowerCase();
  const found = (all ?? []).filter((w) => !q || `${w.name} ${w.description}`.toLowerCase().includes(q));
  const rows: Row[] = [NONE, ...found.map((w) => ({ name: w.name, label: w.name, hint: w.description }))];
  // A search puts the cursor on the first match, so Enter picks it and not "None".
  const at = Math.min(cursor, rows.length - 1);

  const pick = async (name: string | null) => {
    setOpen(false, true);
    if (!sessionId) return;
    try {
      const r = await postWorkflow(sessionId, name);
      changeMeta(sessionId, (m) => ({ ...m, workflow: r.workflow }));
    } catch (e) {
      notify(`Workflow not ${name ? "chosen" : "cleared"}: ${errorMessage(e)}`);
    }
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setCursor((at + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length);
    } else if (e.key === "Enter") {
      // The chooser sits in the composer's form: Enter picks and sends nothing.
      e.preventDefault();
      void pick(rows[at].name);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      setOpen(false, true);
    }
  };

  const tip = chosen ? `Workflow: ${chosen}. Your next message starts a run of it.` : "Choose a workflow: your next message then starts a run of it";
  return (
    <div ref={root} className="wf">
      <button
        ref={trigger}
        type="button"
        className={`plan-toggle wf-chip${chosen ? " on" : ""}`}
        title={tip}
        aria-label={tip}
        aria-haspopup="listbox"
        aria-expanded={open}
        disabled={!sessionId}
        onClick={() => setOpen(!open)}
      >
        <span className="wf-chip-name">{chosen ?? "Workflow"}</span>
      </button>
      {open && (
        <div className="pop wf-pop" onKeyDown={onKeyDown}>
          <input
            className="wf-search"
            type="text"
            autoFocus
            value={query}
            placeholder="Search workflows"
            aria-label="Search workflows"
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-activedescendant={`${listId}-${at}`}
            onChange={(e) => {
              setQuery(e.target.value);
              setCursor(e.target.value.trim() ? 1 : 0);
            }}
          />
          <ul id={listId} className="wf-list" role="listbox" aria-label="Workflows">
            {rows.map((row, i) => (
              <li
                key={row.name ?? ""}
                id={`${listId}-${i}`}
                role="option"
                aria-selected={i === at}
                data-workflow={row.name ?? ""}
                className={`pop-item wf-row${i === at ? " cursor" : ""}`}
                onMouseEnter={() => setCursor(i)}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => void pick(row.name)}
              >
                <span className="wf-text">
                  <span className="wf-label">{row.label}</span>
                  <span className="pop-hint">{row.hint}</span>
                </span>
                {row.name === chosen && (
                  <span className="pop-check">
                    <Icon name="check" size={14} />
                  </span>
                )}
              </li>
            ))}
          </ul>
          {failed && <div className="wf-note" role="alert">{failed}</div>}
          {!failed && all === null && <div className="wf-note">Reading the workflows...</div>}
          {all !== null && found.length === 0 && <div className="wf-note">{q ? "No workflow matches." : "No workflow."}</div>}
        </div>
      )}
    </div>
  );
}
