// The spend guard's card (spend.md section 3.1): a model request over the owner's ask line, with its three answers. Send covers the
// rest of this turn up to three times the estimate; Summarize first compacts the conversation, then sends; Cancel ends the turn.
// Never remembered. The model's name and the numbers come from the daemon's own count, shown as plain text.
import type { ApprovalRequest } from "../api";
import { answerApproval, decideApproval } from "../store";
import { moneyText } from "../contextUsage";
import "./plan.css";

interface SpendInput {
  model?: string;
  tokens?: number;
  estimateMicro?: number;
  currency?: string;
  coverTimes?: number;
  summarizer?: string;
}

export default function SpendCard({ request }: { request: ApprovalRequest }) {
  const input = (typeof request.input === "object" && request.input !== null ? request.input : {}) as SpendInput;
  const times = input.coverTimes ?? 3;
  const cover = input.estimateMicro != null && input.currency ? moneyText(input.estimateMicro * times, input.currency, true) : null;
  return (
    <section className="approval-card spend-card" aria-label="Expensive request" data-kind="spend">
      <div className="approval-title">
        {request.summary} <span className="risk risk-medium">cost</span>
      </div>
      <div className="approval-reason">{request.reason}</div>
      <ul className="spend-help">
        <li>
          <b>Send</b>: sends it; later requests of this turn up to {cover ?? `${times} times this`} do not ask again.
        </li>
        <li>
          <b>Summarize first</b>: summarizes the conversation{input.summarizer ? ` with ${input.summarizer}` : " with the chat model (no fast model is set)"}, then sends the shorter request.
        </li>
        <li>
          <b>Cancel</b>: nothing is sent and the turn ends.
        </li>
      </ul>
      <div className="approval-actions">
        <button className="primary" onClick={() => void decideApproval(request.requestId, "allowOnce")}>
          Send
        </button>
        <button onClick={() => void answerApproval(request.requestId, { choice: "summarize" })}>Summarize first</button>
        <button className="danger" onClick={() => void decideApproval(request.requestId, "deny")}>
          Cancel
        </button>
      </div>
    </section>
  );
}
