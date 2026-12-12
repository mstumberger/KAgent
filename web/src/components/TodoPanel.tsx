// The todo list of the open chat (plan-todo.md section 1): in the Progress section of
// the work panel. The ticks are the orchestrator's: `todo_write` sets the status, the
// owner never checks progress. The owner's click on a task that is not done marks it
// done; Clear removes the list. Both send the whole changed list to
// PUT /api/sessions/:id/todo.
import { useState } from "react";
import "./todo.css";
import { type TodoItem } from "../api";
import { saveTodo, useStore } from "../store";

/** The list after item `index` is marked done: a done item stays as it is (only the agent reopens it). */
function markedDone(items: TodoItem[], index: number): TodoItem[] {
  return items.map((item, i) => (i === index && item.status !== "completed" ? { ...item, status: "completed" } : item));
}

export default function TodoPanel({ sessionId }: { sessionId: string | null }) {
  const s = useStore();
  const items = sessionId ? (s.todos[sessionId] ?? []) : [];
  // One request at a time: a click waits for the answer of the one before, so every list is built on the stored one.
  const [busy, setBusy] = useState(false);
  if (!sessionId || items.length === 0) return null;
  const done = items.filter((item) => item.status === "completed").length;
  const send = async (next: TodoItem[]) => {
    setBusy(true);
    try {
      await saveTodo(sessionId, next);
    } catch {
      // The store shows why, as a notice in the header.
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="todo-panel" aria-label="Todo list" aria-busy={busy}>
      <div className="todo-head">
        <span className="todo-title">To do</span>
        <span className="todo-count">
          {done} of {items.length}
        </span>
        <button type="button" className="todo-clear" disabled={busy} onClick={() => void send([])}>
          Clear
        </button>
      </div>
      <ul className="todo-items">
        {items.map((item, i) => (
          <li key={i} className={`todo-item ${item.status}`}>
            <button
              type="button"
              className="todo-line"
              disabled={busy || item.status === "completed"}
              aria-label={`Mark done: ${item.content}`}
              onClick={() => void send(markedDone(items, i))}
            >
              <span className="todo-tick" aria-hidden="true" />
              <span className="todo-text">{item.content}</span>
              {item.status === "in_progress" && <span className="todo-state">in progress</span>}
              {item.priority === "high" && (
                <abbr className="todo-high" title="High priority">
                  !
                </abbr>
              )}
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
