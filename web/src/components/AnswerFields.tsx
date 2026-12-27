// The fields of a subagent's answer under its card (agents.md section 12). They come from the daemon's answer fact, which its
// code made, not from the answer's text; the values are a model's words and are shown as plain text.
import { useEffect, useState } from "react";
import { agentsApi, type AnswerFact } from "../settings/subagents/api";

const shown = (v: unknown) => (v === null ? "not there" : [...JSON.stringify(v)].slice(0, 200).join(""));

export default function AnswerFields({ childId }: { childId: string }) {
  const [fact, setFact] = useState<AnswerFact | null>(null);
  useEffect(() => {
    let stale = false;
    agentsApi.answer(childId).then(
      (f) => {
        if (!stale) setFact(f);
      },
      () => {
        // The subagent's session was deleted: the report's line stays.
      },
    );
    return () => {
      stale = true;
    };
  }, [childId]);

  if (!fact) return null;
  return (
    <div data-answer={childId}>
      {!fact.valid && <p className="agent-answer-bad">Did not follow its answer shape: {fact.problems.join("; ")}</p>}
      <dl className="agent-answer">
        {Object.entries(fact.fields).map(([name, value]) => (
          <div key={name} style={{ display: "contents" }}>
            <dt>{name}</dt>
            <dd>{shown(value)}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}
