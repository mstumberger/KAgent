// The panel of a side question above the composer (side-question.md section 1): the question, the answer as it is written, and what
// can be done with it. Nothing here is part of the conversation.
import { useState } from "react";
import { chargeText, moneyText } from "../../contextUsage";
import { label } from "../../picker";
import Markdown from "../Markdown";
import { OutsideText } from "../outsideText";
import { askSide, busy, closeSide, stopSide, useSide } from "./side";
import "./side.css";

function AskBox({ session }: { session: string }) {
  const [text, setText] = useState("");
  const ask = () => {
    if (text.trim()) askSide(session, text.trim());
  };
  return (
    <form
      className="btw-ask"
      onSubmit={(e) => {
        e.preventDefault();
        ask();
      }}
    >
      <textarea
        rows={2}
        maxLength={4000}
        autoFocus
        aria-label="Side question"
        placeholder="Ask about this conversation"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing) return;
          e.preventDefault();
          ask();
        }}
      />
      <button className="primary" disabled={!text.trim()}>
        Ask
      </button>
    </form>
  );
}

/** `onMove`: the question goes into the composer, not sent. `outside`: the conversation holds a stranger's words (a mailbox watch's), so
 * an address in the answer is text, as in the conversation itself (mail-watch.md section 8). */
export default function SidePanel({ session, outside = false, onMove }: { session: string | null; outside?: boolean; onMove: (question: string) => void }) {
  const side = useSide(session);
  const [copied, setCopied] = useState<string | null>(null);
  if (!session || !side) return null;
  const copy = () => void navigator.clipboard?.writeText(side.text).then(() => setCopied(side.text), () => {});
  const over = side.phase === "done" || side.phase === "stopped" || side.phase === "failed";
  return (
    <section
      className="btw-panel"
      aria-label="Side question"
      data-phase={side.phase}
      onKeyDown={(e) => {
        if (e.key === "Escape") closeSide(session);
      }}
    >
      <div className="btw-head">
        <span className="btw-tag">Side question</span>
        {side.model && <span className="btw-model">{label(side.model)}</span>}
        {side.cost && <span className="btw-cost">{chargeText(side.cost)}</span>}
        <button type="button" className="btw-close" onClick={() => closeSide(session)}>
          Close
        </button>
      </div>
      {side.phase === "open" ? (
        <AskBox session={session} />
      ) : (
        <div className="btw-body">
          <p className="btw-question">{side.question}</p>
          {side.text && (
            <OutsideText value={outside}>
              <Markdown text={side.text} live={busy(side)} />
            </OutsideText>
          )}
          {busy(side) && !side.text && (
            <p className="btw-note" role="status">
              {side.waits ? "Waiting: this model answers one question at a time." : "Waiting for the answer..."}
            </p>
          )}
          {side.phase === "price" && side.price && (
            <p className="btw-note" role="status">
              This question costs about {moneyText(side.price.estimateMicro, side.price.currency, false)}: it sends the whole conversation.
            </p>
          )}
          {side.phase === "stopped" && <p className="btw-note">Stopped.</p>}
          {side.phase === "failed" && (
            <p className="btw-error" role="alert">
              {side.error || "No answer."}
            </p>
          )}
        </div>
      )}
      <div className="btw-foot">
        <span className="btw-note">Not part of the conversation. KAgent's work does not know about it.</span>
        {side.phase === "writing" && (
          <button type="button" onClick={() => void stopSide(session)}>
            Stop
          </button>
        )}
        {side.phase === "price" && side.price && (
          <>
            <button type="button" className="primary" onClick={() => askSide(session, side.question, side.price?.estimateMicro)}>
              Ask
            </button>
            <button type="button" onClick={() => closeSide(session)}>
              Cancel
            </button>
          </>
        )}
        {over && side.text && (
          <button type="button" onClick={copy}>
            {copied === side.text ? "Copied" : "Copy"}
          </button>
        )}
        {over && (
          <button type="button" onClick={() => onMove(side.question)}>
            Ask in the conversation
          </button>
        )}
      </div>
    </section>
  );
}
