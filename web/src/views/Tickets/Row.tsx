// One ticket as a row of the list, or as a card of the board.
import type { KeyboardEvent } from "react";
import type { Ticket, TState } from "./api";
import { PRIORITY_LABEL, STATES, needsText } from "./model";
import MoveMenu from "./MoveMenu";
import KindPick, { noKind } from "./KindPick";
import DeskMark from "./DeskMark";
import type { Pick } from "./model";

interface Props {
  ticket: Ticket;
  card?: boolean;
  selected: boolean;
  /** The project name is shown when more than one project is. */
  project?: string;
  onOpen: (key: string) => void;
  onMove: (key: string, state: TState) => void;
  /** The kind picker of a ticket that has none. */
  pick: Pick;
}

export default function Row({ ticket: t, card = false, selected, project, onOpen, onMove, pick }: Props) {
  // `[` and `]` move the focused card or row to the previous or next state.
  const key = (e: KeyboardEvent) => {
    if (e.target !== e.currentTarget) return;
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      onOpen(t.key);
    } else if (e.key === "[" || e.key === "]") {
      const at = STATES.indexOf(t.state) + (e.key === "]" ? 1 : -1);
      if (at >= 0 && at < STATES.length) onMove(t.key, STATES[at]);
    }
  };
  return (
    <div
      className={`tk-item${card ? " card" : " row"}${selected ? " selected" : ""} pr-${t.priority}`}
      data-key={t.key}
      data-state={t.state}
      role="button"
      tabIndex={0}
      aria-label={`${t.key} ${t.title}`}
      aria-pressed={selected}
      draggable={card}
      onDragStart={(e) => {
        e.dataTransfer.setData("text/plain", t.key);
        e.dataTransfer.effectAllowed = "move";
      }}
      onClick={() => onOpen(t.key)}
      onKeyDown={key}
    >
      <span className="tk-key">{t.key}</span>
      <span className="tk-title">{t.title}</span>
      {t.priority !== "none" && <span className={`tk-pri pr-${t.priority}`} title={PRIORITY_LABEL[t.priority]}>{PRIORITY_LABEL[t.priority]}</span>}
      {t.labels.map((l) => (
        <span key={l} className="tk-label">{l}</span>
      ))}
      {(t.missing?.length ?? 0) > 0 && <span className="tk-needs" title="The daemon says what is missing; open it to answer">{needsText(t)}</span>}
      {(t.outOfLine?.length ?? 0) > 0 && <span className="tk-ool" title="A linked ticket changed">Out of line ({t.outOfLine?.length})</span>}
      {project && <span className="tk-project">{project}</span>}
      {t.assignee && <span className="tk-assignee" title="Assigned to the owner">me</span>}
      {noKind(t) && <KindPick ticket={t} isSelf={pick.isSelf(t)} onPick={pick.choose} />}
      {t.desk && !noKind(t) && <DeskMark desk={t.desk} />}
      <MoveMenu ticket={t} onMove={onMove} />
    </div>
  );
}
