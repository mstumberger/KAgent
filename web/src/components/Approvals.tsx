// Approval cards: summary, risk, why it asks, the dry-run preview (apt simulation,
// old -> new value, diff) and the decision buttons. Shared by Chat and Voice. A plan to
// approve (plan mode) has its own card, PlanCard; a question to the owner (ask_owner,
// tools.md section 19b) has QuestionCard with its options as buttons; an expensive model request (spend.md section 3.1) has
// SpendCard with Send, Summarize first and Cancel.
import { useState } from "react";
import PlanCard from "./PlanCard";
import SpendCard from "./SpendCard";
import type { ApprovalRequest } from "../api";
import { answerApproval, decideApproval, useStore } from "../store";
import "./root.css";

export default function Approvals() {
  const s = useStore();
  if (s.approvals.length === 0) return null;
  return (
    <div className="approvals">
      {s.approvals.map((a) =>
        a.kind === "plan" ? <PlanCard key={a.requestId} request={a} /> : a.kind === "question" ? <QuestionCard key={a.requestId} a={a} /> : a.kind === "spend" ? <SpendCard key={a.requestId} request={a} /> : <ToolCard key={a.requestId} a={a} />,
      )}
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
        <span className="approval-agent-name">{visible(agent.name)}</span> is an agent outside KAgent and asks you to run this. Nothing runs unless you allow it here.
      </div>
      <ol className="approval-agent-calls" aria-label="What will run">
        {callsOf(input).map((c, i) => (
          <li key={i}>
            <code>{visible(c.tool)}</code> <code>{visible(JSON.stringify(c.input))}</code>
          </li>
        ))}
      </ol>
      <div className="approval-agent-says" role="note">
        <span className="approval-agent-label">The agent says (its own words, not KAgent's)</span>
        <q>{visible(agent.reason)}</q>
      </div>
    </div>
  );
}

/** The text a call runs: the command of the shell, or what is typed into a terminal or a window. */
function commandOf(a: ApprovalRequest): { label: string; text: string; cwd?: string } | null {
  if (typeof a.input !== "object" || a.input === null) return null;
  const { command, text, cwd } = a.input as { command?: unknown; text?: unknown; cwd?: unknown };
  if (a.tool === "shell" && typeof command === "string") return { label: "The whole command", text: command, cwd: typeof cwd === "string" && cwd ? cwd : undefined };
  if ((a.tool === "terminal" || a.tool === "input") && typeof text === "string" && text) return { label: "The whole text it types", text };
  return null;
}

/** A character that is not seen, or turns the text around it, as `U+XXXX`: what is shown is what runs. */
const HIDDEN = /(?![\n\t])[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\u115f\u1160\u3164\uffa0]/gu;
function visible(text: string): string {
  return text.replace(HIDDEN, (c) => `[U+${(c.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, "0")}]`);
}

/** The complete command, never cut: long lines wrap, a long text scrolls and says how long it is. Plain text, never markup. */
function WholeCommand({ a }: { a: ApprovalRequest }) {
  const c = commandOf(a);
  if (!c) return null;
  const lines = c.text.split("\n").length;
  return (
    <div className="approval-command">
      <div className="approval-command-head">
        {c.label}
        {lines > 10 || c.text.length > 800 ? ` (${lines} ${lines === 1 ? "line" : "lines"}, ${c.text.length} characters: scroll to read all of it)` : ""}
        {c.cwd ? <> in <code>{visible(c.cwd)}</code></> : null}
      </div>
      <pre className="approval-command-text" tabIndex={0} aria-label={c.label}>{visible(c.text)}</pre>
    </div>
  );
}

/** The card of one tool call. */
function ToolCard({ a }: { a: ApprovalRequest }) {
  return (
    <div className={`approval-card ${a.privileged ? "privileged" : ""} ${a.agent ? "agent" : ""}`} data-agent={a.agent?.name}>
      {a.agent && <AgentSays agent={a.agent} input={a.input} />}
      <div className="approval-title">
        {visible(a.summary)} <span className={`risk risk-${a.risk}`}>{a.risk}</span>
        {a.privileged && <span className="risk risk-critical">root</span>}
      </div>
      <div className={`approval-reason${a.rootAction && a.destructive ? " root-banner-destructive" : ""}`}>{visible(a.reason)}</div>
      {a.rootAction && (
        <div className="root-banner" role="note">
          <span className="root-banner-badge">{a.privileged ? "runs as root" : a.tool === "ack_alerts" ? "acknowledges alerts" : "changes the router"}</span>
          <span>Asks every time; never remembered.</span>
          <span>{a.voiceOk ? "You may also say \"confirm\" out loud." : "Confirm here: a spoken yes does not answer this card."}</span>
        </div>
      )}
      <WholeCommand a={a} />
      {a.preview && <pre className="approval-preview">{visible(a.preview)}</pre>}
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

/** One question of an ask_owner card (tools.md section 19b). */
interface AskQuestion {
  question: string;
  header: string;
  options: { label: string; description?: string; preview?: string }[];
  multiSelect?: boolean;
}

/** The questions of an ask_owner card, checked: they are `request.input.questions`. */
function questionsOf(input: unknown): AskQuestion[] {
  if (typeof input !== "object" || input === null) return [];
  const questions = (input as { questions?: unknown }).questions;
  return Array.isArray(questions) ? (questions as AskQuestion[]) : [];
}

/** The card of ask_owner: every question with its options as buttons, a free "Other" text, and one Send. */
function QuestionCard({ a }: { a: ApprovalRequest }) {
  const questions = questionsOf(a.input);
  const [picks, setPicks] = useState<Record<number, string[]>>({});
  const [other, setOther] = useState<Record<number, string>>({});
  if (questions.length === 0) return <ToolCard a={a} />;
  const send = () => {
    const answers: Record<string, string | string[]> = {};
    questions.forEach((q, i) => {
      const free = (other[i] ?? "").trim();
      if (free) answers[q.question] = free;
      else {
        const picked = picks[i] ?? [];
        if (picked.length > 0) answers[q.question] = q.multiSelect ? picked : picked[0];
      }
    });
    void answerApproval(a.requestId, answers);
  };
  const toggle = (i: number, label: string, multi: boolean) => {
    const have = picks[i] ?? [];
    setPicks({ ...picks, [i]: multi ? (have.includes(label) ? have.filter((l) => l !== label) : [...have, label]) : [label] });
  };
  return (
    <section className="approval-card question-card" aria-label="Question">
      {questions.map((q, i) => (
        <div className="question" key={q.question}>
          <div className="question-head">
            <span className="question-header">{q.header}</span>
            <span className="question-text">{q.question}</span>
          </div>
          <div className="q-options">
            {q.options.map((o) => (
              <button key={o.label} className={`q-option ${(picks[i] ?? []).includes(o.label) ? "picked" : ""}`} onClick={() => toggle(i, o.label, q.multiSelect ?? false)}>
                <span className="q-label">{o.label}</span>
                {o.description ? <span className="q-description">{o.description}</span> : null}
                {o.preview ? <span className="q-preview">{o.preview}</span> : null}
              </button>
            ))}
          </div>
          <input className="q-other" aria-label="Other" placeholder="Other: type an answer" value={other[i] ?? ""} onChange={(e) => setOther({ ...other, [i]: e.target.value })} />
        </div>
      ))}
      <div className="approval-actions">
        <button className="primary" onClick={send}>
          Send answers
        </button>
        <button className="danger" onClick={() => void decideApproval(a.requestId, "deny")}>
          Dismiss
        </button>
      </div>
    </section>
  );
}
