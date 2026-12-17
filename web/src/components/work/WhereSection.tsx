// "Where it is" (agent-loop.md E.5): the task file of a running long turn, read-only. The goal, what is done, what is open, the
// notes the model kept. Hidden while no turn runs or the conversation has no task file.
import { useStore } from "../../store";
import WorkSection from "./WorkSection";
import { parseWhere } from "./where";

export default function WhereSection({ sessionId }: { sessionId: string }) {
  const s = useStore();
  const text = (s.taskText[sessionId] ?? "").trim();
  if (!text || !s.running.has(sessionId)) return null;
  const w = parseWhere(text);
  const open = w.doing.length + w.left.length;
  return (
    <WorkSection id="where" title="Where it is" count={`${w.done.length} done, ${open} open`} hasSomething>
      <div className="work-where" data-testid="where-it-is">
        {w.goal && (
          <div className="where-goal">
            <span className="where-label">Goal</span> {w.goal}
          </div>
        )}
        {w.latest && (
          <div className="where-goal">
            <span className="where-label">Latest request</span> {w.latest}
          </div>
        )}
        {w.doing.length > 0 && <WhereList label="In progress" items={w.doing} />}
        {w.left.length > 0 && <WhereList label="Left" items={w.left} />}
        {w.done.length > 0 && <WhereList label="Done" items={w.done.slice(-5)} />}
        {w.notes.length > 0 && <WhereList label="Notes" items={w.notes} />}
      </div>
    </WorkSection>
  );
}

function WhereList({ label, items }: { label: string; items: string[] }) {
  return (
    <div className="where-block">
      <div className="where-label">{label}</div>
      <ul>
        {items.map((item, i) => (
          <li key={i}>{item}</li>
        ))}
      </ul>
    </div>
  );
}
