// The messages of a conversation as the transcript draws them: a bubble per message, a card per
// tool result. Chat and the side pane of a subagent (components/work/SubagentPane.tsx) both draw them.
import { memo, useState } from "react";
import type { Message } from "../api";
import Markdown from "./Markdown";
import { AgentNote } from "./AgentsCard";
import MessageImages from "./MessageImages";
import DocumentCards from "./DocumentCards";
import { splitDocuments } from "../documents";
import { countRender } from "../perfCount";
import ArtifactCard from "./ArtifactCard";
import "./artifact.css";
import { splitMarkers } from "../artifacts";
import MediaJobCard from "./MediaJobCard";
import { splitJobMarkers } from "../mediaJobs";
import { TOOL_RESULT_LABEL, toolResultKind } from "./toolResult";
import { ResearchNote } from "./research/ResearchCard";
import { reportOf } from "./research/research";
import MessageActions from "./fork/MessageActions";
import { EditedDiagram } from "./diagram/DiagramBlock";
import ChangeList from "./diagram/ChangeList";

export function ToolCard({ m, sessionId }: { m: Message; sessionId?: string | null }) {
  const [open, setOpen] = useState(false);
  const kind = toolResultKind(m.content, m.isError);
  // The files a tool made (media.md section 2): a card each under the call, always shown, never part of the output text.
  // A media job (media.md section 9.5): its card under the call, the marker never part of the output text.
  // Only a create_video or create_music result holds a job marker; any other tool's output is not read for one (review S7).
  const { jobs, text: rest } = m.toolName === "create_video" || m.toolName === "create_music" ? splitJobMarkers(m.content) : { jobs: [], text: m.content };
  const { markers, text } = splitMarkers(rest);
  const isError = kind === "error";
  const card = (
    <div className={`tool-card ${isError ? "tool-error" : ""} tool-${kind} ${open ? "open" : ""}`}>
      <button className="tool-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className={`tool-mark ${kind === "ok" ? "ok" : kind === "error" ? "bad" : kind === "shown" ? "info" : "warn"}`} aria-hidden="true" />
        <span className="tool-name">{m.toolName}</span>
        <span className="tool-state">{TOOL_RESULT_LABEL[kind]}</span>
        <span className="tool-toggle">{open ? "hide output" : "output"}</span>
      </button>
      {m.toolName === "home" && <HomeOutcome text={text} />}
      {open && <pre className="tool-body">{text.slice(0, 4000)}</pre>}
    </div>
  );
  if (markers.length === 0 && jobs.length === 0) return card;
  return (
    <div className="tool-with-artifacts">
      {card}
      <div className="tool-artifacts">
        {jobs.map((job) => (
          <MediaJobCard key={job.id} sessionId={sessionId ?? null} marker={job} />
        ))}
        {markers.map((marker) => (
          <ArtifactCard key={marker.id} sessionId={sessionId ?? null} marker={marker} />
        ))}
      </div>
    </div>
  );
}

/**
 * What an action of the `home` tool did, readable without opening the output (home-assistant.md section 9): its outcome lines
 * ("- Kitchen lamp (light.kitchen): asked turn on; now on: done."), at most 20, as plain text. The names come from devices on the
 * network: React escapes them, nothing is markup.
 */
function HomeOutcome({ text }: { text: string }) {
  const lines = text.split("\n").filter((l) => l.startsWith("- ")).slice(0, 20);
  if (lines.length === 0) return null;
  return (
    <ul className="tool-home" data-testid="home-outcome">
      {lines.map((l, i) => (
        <li key={i} className={/NOT DONE/.test(l) ? "bad" : /still changing/.test(l) ? "warn" : undefined}>
          {l.slice(2, 300)}
        </li>
      ))}
    </ul>
  );
}

/** The first line of a stored note: the marker the daemon puts before the notes. */
const NOTE_HEADER = /^\[note from the daemon[^\]]*\]\n?/;

function DaemonNote({ m }: { m: Message }) {
  const lines = m.content.replace(NOTE_HEADER, "").split("\n").map((l) => l.replace(/^- /, "")).filter(Boolean);
  return (
    <div className="bubble note" role="note">
      <span className="via">daemon note</span>
      {lines.map((l, i) => (
        <div key={i} className="content">{l}</div>
      ))}
    </div>
  );
}

/** Memoised by its props: a stored message is drawn once and again only when its object changes (ui-performance.md section 3.1). */
/** `index` is the place of a stored message: with it the bubble offers "Fork from here" and, on the owner's own, "Edit" (fork.md). */
export const Bubble = memo(function Bubble({ m, streaming, thinking, sessionId, index }: { m: Message; streaming?: string; thinking?: string; sessionId?: string | null; index?: number }) {
  countRender("Bubble");
  if (m.role === "tool") return <ToolCard m={m} sessionId={sessionId} />;
  const isUser = m.role === "user";
  const via = (m as { via?: string }).via;
  // What a subagent or a background task reported to the session (agents.md sections 3 and 4):
  // stored as a message of the user, shown as a report.
  // A report of a subagent or of a background task has a note of its own.
  if (isUser && via === "agent") {
    // The report of a deep research (research.md): a line that opens it, not its text a second time.
    const report = sessionId ? reportOf(m.content) : null;
    return report && sessionId ? <ResearchNote session={sessionId} {...report} /> : <AgentNote m={m} />;
  }
  // A note of the daemon into a running turn (agent-loop.md C.1): its own dimmed line, never the owner's bubble.
  if (isUser && via === "note") return <DaemonNote m={m} />;
  // A flow the owner edited (diagrams.md section 13.8): the drawing and the changes, not the text the daemon wrote for the model.
  if (isUser && m.diagramEdit) {
    return (
      <div className="bubble user dg-edited">
        {index !== undefined && sessionId && <MessageActions sessionId={sessionId} index={index} mine={false} text={m.diagramEdit.changes.map((c) => c.text).join("\n")} />}
        <span className="via">edited by you</span>
        <ChangeList changes={m.diagramEdit.changes} />
        <EditedDiagram raw={m.diagramEdit.diagram} />
      </div>
    );
  }
  const text = (streaming !== undefined ? streaming : m.content) || "";
  // A step that only calls tools has no words: its results show as tool chips.
  if (!isUser && !text && !thinking && m.toolCalls && m.toolCalls.length > 0) return null;
  const images = isUser ? (m.images ?? []) : [];
  // A PDF on the message: the daemon stored its text after what the owner typed (ocr.md section 12.8); it is drawn folded.
  const docs = isUser ? splitDocuments(text) : null;
  const shown = docs && docs.blocks.length > 0 ? docs.typed : text;
  const actions = index !== undefined && sessionId && streaming === undefined && (shown || text);
  return (
    <div className={`bubble ${isUser ? "user" : "assistant"}`}>
      {actions && <MessageActions sessionId={sessionId} index={index} mine={isUser && (via === undefined || via === "text" || via === "voice")} text={shown} />}
      {via === "voice" && <span className="via">voice</span>}
      {via === "telegram" && <span className="via">telegram</span>}
      {thinking && (
        <details className="thinking">
          <summary>thinking</summary>
          <pre>{thinking}</pre>
        </details>
      )}
      {images.length > 0 && <MessageImages sessionId={sessionId ?? null} images={images} />}
      {(shown || (images.length === 0 && !docs?.blocks.length)) && <div className="content">{isUser ? shown : text ? <Markdown text={text} live={streaming !== undefined} /> : <span className="typing" aria-label="working" />}</div>}
      {docs && docs.blocks.length > 0 && <DocumentCards blocks={docs.blocks} />}
    </div>
  );
});
