// The two buttons on a message (fork.md section 4): "Fork from here" on any message, "Edit" on the owner's own. They show on
// hover and on focus of the bubble, and are disabled, with the reason, while the conversation runs or an approval waits.
import { useStore } from "../../store";
import Icon from "../Icon";
import { askName, forkName, startEdit } from "./edit";
import "./fork.css";

interface Props {
  sessionId: string;
  index: number;
  /** The message is the owner's own (typed or spoken): it can be edited. */
  mine: boolean;
  text: string;
}

export default function MessageActions({ sessionId, index, mine, text }: Props) {
  const s = useStore();
  const running = s.running.has(sessionId);
  const approval = s.approvals.some((a) => a.sessionId === sessionId);
  const why = running ? "Wait for the turn to end or stop it first" : approval ? "Answer the approval first" : "";
  const title = s.metas[sessionId]?.title ?? "";
  return (
    <span className="msg-actions" role="group" aria-label="Message actions">
      <button type="button" className="msg-action" data-testid="fork-here" aria-label="Fork from here" title={why || "Fork from here"} disabled={!!why} onClick={() => askName({ session: sessionId, index, proposal: forkName(title), edit: false, text: "" })}>
        <Icon name="fork" size={13} />
      </button>
      {mine && (
        <button type="button" className="msg-action" data-testid="edit-message" aria-label="Edit" title={why || "Edit this message and continue from here"} disabled={!!why} onClick={() => startEdit(sessionId, index, text)}>
          <Icon name="pencil" size={13} />
        </button>
      )}
    </span>
  );
}
