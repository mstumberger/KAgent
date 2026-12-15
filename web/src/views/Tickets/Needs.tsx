// What a ticket still needs (factory.md section 8.4): the daemon's questions, and a field to answer in place. The block decides
// nothing: `missing` is what the daemon sent.
import { useState } from "react";
import type { Change, Missing } from "./api";

interface Props {
  /** The heading: "Needs 2 answers" or "To move it to To do, answer:". */
  heading: string;
  missing: Missing[];
  /** What goes with the answer in the same change (the state he wanted, the kind he chose). */
  extra: Change;
  onAnswer: (change: Change) => Promise<void>;
}

export default function Needs({ heading, missing, extra, onAnswer }: Props) {
  const [text, setText] = useState("");
  const lines = text.split("\n").map((l) => l.trim()).filter(Boolean);
  const wantsDone = missing.some((m) => m.item === "doneWhen");
  const wantsProject = missing.some((m) => m.item === "project");
  return (
    <div className="tk-needs-block" role="group" aria-label="What this ticket needs">
      <div className="tk-needs-head">{heading}</div>
      <ul>
        {missing.map((m) => (
          <li key={m.item} data-item={m.item}>{m.question}</li>
        ))}
      </ul>
      {wantsProject && <div className="tk-needs-why">A ticket stays in the project it was made in: make it again in that project, or change its kind.</div>}
      {wantsDone && (
        <>
          <label className="tk-field" htmlFor="tk-needs-done">
            <span>Done when (one line each)</span>
            <textarea id="tk-needs-done" rows={2} value={text} onChange={(e) => setText(e.target.value)} />
          </label>
          <button type="button" className="primary" disabled={lines.length === 0} onClick={() => void onAnswer({ ...extra, doneWhen: lines }).then(() => setText(""), () => undefined)}>Answer</button>
        </>
      )}
    </div>
  );
}
