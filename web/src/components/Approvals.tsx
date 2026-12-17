// Approval cards: summary, risk, why it asks, the dry-run preview (apt simulation,
// old -> new value, diff) and the decision buttons. Shared by Chat and Voice. A plan to
// approve (plan mode) has its own card, PlanCard.
import PlanCard from "./PlanCard";
import type { ApprovalRequest } from "../api";
import { decideApproval, useStore } from "../store";
import "./root.css";

export default function Approvals() {
  const s = useStore();
  if (s.approvals.length === 0) return null;
  return (
    <div className="approvals">
      {s.approvals.map((a) => (a.kind === "plan" ? <PlanCard key={a.requestId} request={a} /> : <ToolCard key={a.requestId} a={a} />))}
    </div>
  );
}

/** The calls of an outside agent's proposal, as they will run: `[{tool, input}]`. */
function callsOf(input: unknown): { tool: string; input: unknown }[] {
  return Array.isArray(input) ? input.filter((c): c is { tool: string; input: unknown } => typeof c?.tool === "string") : [];
}

/** Who asks, and the agent's own words in a box of their own: plain text, never markdown or a link, never as KAgent's. */
function AgentSays({ agent, input }: { agent: NonNullable<ApprovalRequest["agent"]>; input: unknown }) {
  return (
    <div className="approval-agent">
      <div className="approval-agent-head">
        <span className="approval-agent-name">{agent.name}</span> is an agent outside KAgent and asks you to run this. Nothing runs unless you allow it here.
      </div>
      <ol className="approval-agent-calls" aria-label="What will run">
        {callsOf(input).map((c, i) => (
          <li key={i}>
            <code>{c.tool}</code> <code>{JSON.stringify(c.input)}</code>
          </li>
        ))}
      </ol>
      <div className="approval-agent-says" role="note">
        <span className="approval-agent-label">The agent says (its own words, not KAgent's)</span>
        <q>{agent.reason}</q>
      </div>
    </div>
  );
}

/** The card of one tool call. */
function ToolCard({ a }: { a: ApprovalRequest }) {
  return (
    <div className={`approval-card ${a.privileged ? "privileged" : ""} ${a.agent ? "agent" : ""}`} data-agent={a.agent?.name}>
      {a.agent && <AgentSays agent={a.agent} input={a.input} />}
      <div className="approval-title">
        {a.summary} <span className={`risk risk-${a.risk}`}>{a.risk}</span>
        {a.privileged && <span className="risk risk-critical">root</span>}
      </div>
      <div className={`approval-reason${a.rootAction && a.destructive ? " root-banner-destructive" : ""}`}>{a.reason}</div>
      {a.rootAction && (
        <div className="root-banner" role="note">
          <span className="root-banner-badge">runs as root</span>
          <span>Asks every time; never remembered.</span>
          <span>{a.voiceOk ? "You may also say \"confirm\" out loud." : "Confirm here: a spoken yes does not answer this card."}</span>
        </div>
      )}
      {a.preview && <pre className="approval-preview">{a.preview}</pre>}
      <div className="approval-actions">
        <button className="primary" onClick={() => void decideApproval(a.requestId, "allowOnce")}>
          Allow once
        </button>
        {a.canRemember && (
          <>
            <button onClick={() => void decideApproval(a.requestId, "allowSession")}>This session</button>
            <button onClick={() => void decideApproval(a.requestId, "allowAlways")}>Always</button>
          </>
        )}
        <button className="danger" onClick={() => void decideApproval(a.requestId, "deny")}>
          Deny
        </button>
      </div>
    </div>
  );
}
