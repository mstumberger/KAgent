// The times of a schedule that did not run (automations.md section 10): the last 10, newest first.
import { setPlace, setView } from "../../store";
import { moment, type Decision } from "./api";

const HOW_MANY = 10;

export default function Decisions({ list }: { list: Decision[] }) {
  if (list.length === 0) return null;
  return (
    <div className="task-decisions" aria-label="Times that did not run">
      <div className="hint">Times that did not run</div>
      <ul>
        {list
          .slice(-HOW_MANY)
          .reverse()
          .map((d, i) => (
            <li key={`${d.slot}-${d.decision}-${i}`}>
              <span className="task-run-time">{moment(d.slot)}</span>
              <span className="run-pill">{d.decision.replace(/_/g, " ")}</span>
              <span className="task-run-result">{d.reason}</span>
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
