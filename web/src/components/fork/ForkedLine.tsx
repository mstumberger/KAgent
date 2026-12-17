// "forked from <title>" (fork.md section 4): the original's current title when it is still listed, else the stored one.
import type { SessionMeta } from "../../sessionApi";
import { openSession, useStore } from "../../store";
import "./fork.css";

/** The title of the original of a fork, and whether it is still listed. */
export function originalOf(from: NonNullable<SessionMeta["forkedFrom"]>, sessions: { id: string; title: string }[]): { title: string; listed: boolean } {
  const found = sessions.find((x) => x.id === from.session);
  return { title: (found?.title || from.title || "New session").trim(), listed: !!found };
}

export default function ForkedLine({ from }: { from: NonNullable<SessionMeta["forkedFrom"]> }) {
  const s = useStore();
  const o = originalOf(from, s.sessions);
  return (
    <div className="forked-line" data-testid="forked-from">
      forked from{" "}
      {o.listed ? (
        <button type="button" onClick={() => void openSession(from.session)}>
          {o.title}
        </button>
      ) : (
        <span>{o.title}</span>
      )}
    </div>
  );
}
