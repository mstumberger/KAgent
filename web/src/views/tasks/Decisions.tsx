// The times of a schedule that did not run (automations.md section 10): the last 10, newest first.
import { setPlace, setView } from "../../store";
import { moment, type Decision } from "./api";

const HOW_MANY = 10;

export default function Decisions({ list, title = "Times that did not run" }: { list: Decision[]; title?: string }) {
  if (list.length === 0) return null;
  return (
    <div className="task-decisions" aria-label={title}>
      <div className="hint">{title}</div>
      <ul>
        {list
          .slice(-HOW_MANY)
          .reverse()
          .map((d, i) => (
            <li key={`${d.slot}-${d.decision}-${i}`}>
              <span className="task-run-time">{moment(d.slot)}</span>
              <span className="run-pill">{d.decision.replace(/_/g, " ")}</span>
              <span className="task-run-result">
                {d.reason}
                {d.count && d.decision !== "caught_up" ? ` (${d.count} times${d.key ? `, the last: ${d.key}` : ""})` : d.key && ` (${d.key})`}
              </span>
              {d.run && (
                <button
                  type="button"
                  className="link-btn"
                  onClick={() => {
                    setView("runs");
                    setPlace(d.run ?? null);
                  }}
                >
                  Open {d.run}
                </button>
              )}
            </li>
          ))}
      </ul>
    </div>
  );
}
