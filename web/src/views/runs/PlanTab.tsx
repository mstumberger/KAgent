// The Plan tab (workflows.md section 8): the tasks as a table, the approval card while the plan waits for the owner, the decision
// about a task that needs him, and the questions of the workers.
import { Fragment, useState } from "react";
import Icon from "../../components/Icon";
import { errorMessage, runsApi, type Choice, type Run, type Task, type TaskClass, type TaskEdit } from "./api";
import { StatusDot } from "./Tree";
import { noUsage, parkLine, taskDot, taskWord, usageLine, workerOfTask } from "./model";
import { Attempts, UsageLine } from "./Usage";
import { CheckResults } from "./Checks";
import { HoldCard, RunBudget, TaskBudget } from "./Budget";
import { ClassCell, ClassPicker } from "./Class";
import { RuleCard } from "./Rule";
import { TeamGate, WhoCell } from "./Team";
import { TaskFindings, findingState } from "./Findings";
import { TaskLadder, hasLadder } from "./Ladder";
import { RunGraph } from "./Drawings";

/** Table or graph, kept like other view choices of the page (diagrams.md section 10.1). */
const VIEW_KEY = "kagent.runs.planView";
const VIEWS = [["table", "Table"], ["graph", "Graph"]] as const;
type View = (typeof VIEWS)[number][0];

function storedView(): View {
  try {
    return localStorage.getItem(VIEW_KEY) === "graph" ? "graph" : "table";
  } catch {
    return "table";
  }
}

interface Props {
  run: Run;
  onChanged: (r: Run) => void;
  onOpenWorker: (session: string, title: string) => void;
  onOpenChanges: (task: string) => void;
  onError: (m: string) => void;
}

function Approval({ run, onError, onChanged }: { run: Run; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [edit, setEdit] = useState(false);
  const [tasks, setTasks] = useState<TaskEdit[]>(() => run.tasks.map((t) => ({ id: t.id, title: t.title })));
  // The class of each task as the owner has it now; he can change it before he approves (workflows.md section 19.4).
  const [classes, setClasses] = useState<Record<string, TaskClass>>(() => Object.fromEntries(run.tasks.map((t) => [t.id, t.class ?? "routine"])));
  // The member of each task the owner changed at the gate (workflows.md section 26.3); only those go with the approval.
  const [assignees, setAssignees] = useState<Record<string, string>>({});
  const changed = Object.keys(assignees).filter((id) => assignees[id] !== run.tasks.find((t) => t.id === id)?.team?.assignee);
  const withTeam = (ts: TaskEdit[]) => (changed.length > 0 ? ts.map((t) => (changed.includes(t.id) ? { ...t, assignee: assignees[t.id] } : t)) : ts);
  const withClass = (ts: TaskEdit[]) => withTeam(run.hasClasses ? ts.map((t) => ({ ...t, class: classes[t.id] })) : ts);
  // Without edits, classes or a changed assignee the plan is approved as it is; with two workers the classes always go.
  const payload = edit ? withClass(tasks) : run.hasClasses || changed.length > 0 ? withClass(run.tasks.map((t) => ({ id: t.id }))) : undefined;
  // What holds the approval of a team's plan; a changed assignee is checked again by the daemon when it is sent.
  const held = (run.teamView?.problems.length ?? 0) > 0 && changed.length === 0;
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const act = (f: () => Promise<Run>) => {
    setBusy(true);
    f().then(
      (r) => {
        onChanged(r);
        onError("");
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  const move = (i: number, d: number) => setTasks((ts) => {
    const out = [...ts];
    const j = i + d;
    if (j < 0 || j >= out.length) return ts;
    [out[i], out[j]] = [out[j], out[i]];
    return out;
  });
  return (
    <section className="rn-approval" aria-label="Plan approval">
      <h3>The plan waits for you</h3>
      <p>{run.planSummary || "The planner gave no summary."}</p>
      {edit ? (
        <ul className="rn-edit">
          {tasks.map((t, i) => (
            <li key={t.id}>
              <span className="rn-id">{t.id}</span>
              <input type="text" aria-label={`Title of ${t.id}`} value={t.title ?? ""} onChange={(e) => setTasks((ts) => ts.map((x, k) => (k === i ? { ...x, title: e.target.value } : x)))} />
              {run.hasClasses && <ClassPicker run={run} task={run.tasks.find((x) => x.id === t.id) ?? run.tasks[0]} value={classes[t.id] ?? "routine"} onChange={(c) => setClasses((m) => ({ ...m, [t.id]: c }))} />}
              <button type="button" aria-label={`Move ${t.id} up`} disabled={i === 0} onClick={() => move(i, -1)}><Icon name="chevron" size={12} /></button>
              <button type="button" aria-label={`Move ${t.id} down`} disabled={i === tasks.length - 1} onClick={() => move(i, 1)}><Icon name="chevron" size={12} /></button>
              <button type="button" aria-label={`Remove ${t.id}`} onClick={() => setTasks((ts) => ts.filter((_, k) => k !== i))}><Icon name="close" size={12} /></button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="rn-none">{run.tasks.length} tasks. Edit them to rename, reorder or remove before you approve.</p>
      )}
      {run.hasClasses && !edit && (
        <ul className="rn-classes" aria-label="Class and worker of each task">
          {run.tasks.map((t) => (
            <li key={t.id} data-class-row={t.id}>
              <span className="rn-id">{t.id}</span> <span className="rn-class-title">{t.title}</span>
              <ClassPicker run={run} task={t} value={classes[t.id] ?? "routine"} onChange={(c) => setClasses((m) => ({ ...m, [t.id]: c }))} />
              {t.classNote && <div className="rn-none rn-class-note" data-class-note={t.id}>{t.classNote}</div>}
            </li>
          ))}
        </ul>
      )}
      {run.hasClasses && <p className="rn-none">The class picks the worker. It is fixed when you approve; a rejected plan comes back to this card.</p>}
      {!run.hasClasses && run.tasks.some((t) => t.classNote) && <p className="rn-none">{run.tasks.filter((t) => t.classNote).length} task(s) have a class value that could not be read.</p>}
      <RuleCard run={run} />
      <TeamGate run={run} assignees={assignees} onAssign={(id, m) => setAssignees((a) => ({ ...a, [id]: m }))} />
      <div className="rn-actions">
        <button type="button" className="primary" disabled={busy || tasks.length === 0 || held} onClick={() => act(() => runsApi.approve(run.id, payload))}>Approve plan</button>
        <button type="button" aria-pressed={edit} onClick={() => setEdit(!edit)}>{edit ? "Stop editing" : "Edit tasks"}</button>
      </div>
      <div className="rn-reject">
        <label>
          <span>Reject with a reason</span>
          <textarea rows={2} value={reason} onChange={(e) => setReason(e.target.value)} placeholder="What the planner should change" />
        </label>
        <button type="button" disabled={busy || reason.trim() === ""} onClick={() => act(() => runsApi.reject(run.id, reason.trim()).then((r) => {
          setReason("");
          return r;
        }))}>Reject plan</button>
      </div>
    </section>
  );
}

function Decision({ run, task, onError, onChanged }: { run: Run; task: Task; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [busy, setBusy] = useState(false);
  // The open findings and the declined ones with their reasons (workflows.md section 27.9); an old run lists the last round's.
  const all = task.rounds.flatMap((r) => r.findings);
  const listed = all.some((f) => f.id) ? all.filter((f) => ["open", "reopened", "declined (resolved)"].includes(findingState(f))) : (task.rounds[task.rounds.length - 1]?.findings ?? []);
  const choose = (c: Choice) => {
    setBusy(true);
    runsApi.decide(run.id, task.id, c).then(
      (r) => {
        onChanged(r);
        onError("");
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  return (
    <section className="rn-decision" aria-label={`Decision about ${task.id}`}>
      <h4>{task.id} still has problems after {task.rounds.length} rounds</h4>
      <ul>
        {listed.map((f, i) => (
          <li key={f.id || i} data-severity={f.severity} data-state={findingState(f)}>{f.id ? `${f.id} ` : ""}{f.severity === "must" ? "must" : "should"}: {f.what}{f.file ? ` (${f.file}${f.line ? `:${f.line}` : ""})` : ""}{f.answer?.kind === "declined" ? ` - declined: ${f.answer.why}` : ""}</li>
        ))}
      </ul>
      <div className="rn-actions">
        <button type="button" disabled={busy} onClick={() => choose("more_round")}>One more round</button>
        <button type="button" disabled={busy} onClick={() => choose("accept")}>Accept as is</button>
        <button type="button" className="danger" disabled={busy} onClick={() => choose("drop")}>Drop the task</button>
      </div>
    </section>
  );
}

function Questions({ run, onError, onChanged }: { run: Run; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [text, setText] = useState<Record<string, string>>({});
  const open = run.questions.filter((q) => q.state !== "answered");
  if (open.length === 0) return null;
  const send = (id: string, answer: string) => {
    if (!answer.trim()) return;
    runsApi.answer(run.id, id, answer.trim()).then(
      (r) => {
        onChanged(r);
        onError("");
      },
      (e) => onError(errorMessage(e)),
    );
  };
  return (
    <section className="rn-questions" aria-label="Questions of the workers">
      <h3>Questions</h3>
      {open.map((q) => (
        <div key={q.id} className="rn-question" data-state={q.state}>
          <p><strong>{q.task || "planner"}</strong> asks: {q.text}</p>
          {q.state === "open" && <p className="rn-none">The conversation that started the run may answer first.</p>}
          {q.options.length > 0 && (
            <div className="rn-actions">
              {q.options.map((o) => (
                <button key={o} type="button" onClick={() => send(q.id, o)}>{o}</button>
              ))}
            </div>
          )}
          <div className="rn-answer">
            <input type="text" aria-label={`Answer to ${q.id}`} value={text[q.id] ?? ""} onChange={(e) => setText({ ...text, [q.id]: e.target.value })} onKeyDown={(e) => e.key === "Enter" && send(q.id, text[q.id] ?? "")} />
            <button type="button" onClick={() => send(q.id, text[q.id] ?? "")}>Answer</button>
          </div>
        </div>
      ))}
    </section>
  );
}

/** A task parked for a usage limit: why, until when, and what the owner can do now. */
function Parked({ run, task, onError, onChanged }: { run: Run; task: Task; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [busy, setBusy] = useState(false);
  const act = (f: () => Promise<Run>) => {
    setBusy(true);
    f().then(
      (r) => {
        onChanged(r);
        onError("");
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  return (
    <div className="rn-parked" data-task={task.id}>
      <div className="rn-parked-line">{parkLine(task)}</div>
      {task.park?.reason && <div className="rn-none rn-parked-reason">{task.park.reason}</div>}
      <div className="rn-actions">
        <button type="button" className="primary" disabled={busy} aria-label={`Continue ${task.id} now`} onClick={() => act(() => runsApi.continueTask(run.id, task.id))}>Continue</button>
        <button type="button" className="danger" disabled={busy} aria-label={`Drop ${task.id}`} onClick={() => act(() => runsApi.decide(run.id, task.id, "drop"))}>Drop the task</button>
      </div>
    </div>
  );
}

/** A failed task can be started again by the owner: a new attempt, and what waited for it goes on (workflows.md section 15.3). */
function Retry({ run, task, onError, onChanged }: { run: Run; task: Task; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [busy, setBusy] = useState(false);
  return (
    <div className="rn-actions">
      <button
        type="button"
        className="primary"
        disabled={busy}
        aria-label={`Retry ${task.id}`}
        onClick={() => {
          setBusy(true);
          runsApi.retry(run.id, task.id).then(
            (r) => {
              onChanged(r);
              onError("");
            },
            (e) => onError(errorMessage(e)),
          ).finally(() => setBusy(false));
        }}
      >
        Retry
      </button>
    </div>
  );
}

/** The write-set of a task and its actions, with how many writes were refused (workflows.md section 25.6). */
function WriteSet({ task }: { task: Task }) {
  if (!task.mayChange || task.mayChange.length === 0) return null;
  const actions = task.actions && task.actions.length > 0 ? task.actions : ["edit", "test"];
  const refused = task.writeRefusals?.length ?? 0;
  return (
    <div className="rn-none" data-write-set={task.id}>
      May change: {task.mayChange.map((p, i) => <span key={p}>{i > 0 ? ", " : ""}<code>{p}</code></span>)}; actions: {actions.join(", ")}
      {refused > 0 ? <span data-write-refused={task.id}>; {refused} {refused === 1 ? "write" : "writes"} refused</span> : null}
    </div>
  );
}

export default function PlanTab({ run, onChanged, onOpenWorker, onOpenChanges, onError }: Props) {
  // The class column shows when the definition has two workers, or a task is hard or has a class value that could not be read.
  const showClass = !!run.hasClasses || run.tasks.some((t) => t.class === "hard" || t.classNote);
  const [view, setView] = useState<View>(storedView);
  const show = (v: View) => {
    setView(v);
    try {
      localStorage.setItem(VIEW_KEY, v);
    } catch {
      // no storage: the choice holds while the tab is open
    }
  };
  return (
    <div className="rn-plan">
      {run.state === "awaiting_approval" && <Approval key={run.id + run.tasks.length} run={run} onError={onError} onChanged={onChanged} />}
      <Questions run={run} onError={onError} onChanged={onChanged} />
      <UsageLine usage={run.usage} label="Run total" kind="run" />
      <UsageLine usage={run.plannerUsage} label="of which the planner" kind="planner" />
      <RunBudget run={run} />
      {run.tasks.length > 0 && (
        <div className="rn-views" role="group" aria-label="Show the tasks as">
          {VIEWS.map(([v, word]) => (
            <button key={v} type="button" aria-pressed={view === v} onClick={() => show(v)}>{word}</button>
          ))}
        </div>
      )}
      {run.tasks.length === 0 ? (
        <p className="rn-none">No plan yet.</p>
      ) : view === "graph" ? (
        <RunGraph run={run} onOpenWorker={onOpenWorker} onOpenChanges={onOpenChanges} />
      ) : (
        <table className="rn-table">
          <thead>
            <tr><th>Task</th><th>Status</th><th>Round</th>{showClass && <th>Class</th>}{run.teamView && <th>Who</th>}<th>Worker</th><th>Ticket</th><th><span className="rn-sr">Actions</span></th></tr>
          </thead>
          <tbody>
            {run.tasks.map((t) => {
              const worker = workerOfTask(t);
              return (
                <Fragment key={t.id}>
                <tr data-task={t.id}>
                  <td><span className="rn-id">{t.id}</span> {t.title}<WriteSet task={t} /></td>
                  <td><StatusDot dot={taskDot(t.state)} label="" /> {taskWord(t.state)}{t.error ? <div className="rn-none">{t.error}</div> : null}{noUsage(t.usage) ? null : <div className="rn-used" data-task-usage={t.id}>{usageLine(t.usage!)}</div>}{t.state === "parked" && t.park?.hold ? <HoldCard run={run} task={t} onError={onError} onChanged={onChanged} /> : t.state === "parked" ? <Parked run={run} task={t} onError={onError} onChanged={onChanged} /> : null}<TaskBudget run={run} task={t} />{t.models && Object.keys(t.models).length > 0 ? <div className="rn-none" data-models={t.id}>Model picked by you: {Object.entries(t.models).map(([r, m]) => `${r} ${m}`).join(", ")}</div> : null}{t.state === "failed" ? <Retry run={run} task={t} onError={onError} onChanged={onChanged} /> : null}<Attempts task={t} /><CheckResults task={t} /></td>
                  <td>{t.round > 0 ? t.round : ""}</td>
                  {showClass && <td><ClassCell run={run} task={t} /></td>}
                  {run.teamView && <td><WhoCell run={run} task={t} onChanged={onChanged} onError={onError} /></td>}
                  <td>{worker ? <button type="button" className="rn-link" onClick={() => onOpenWorker(worker, `${t.id}`)}>Open worker</button> : ""}</td>
                  <td>{t.kaTicket ?? ""}{t.ticket ? ` ${t.ticket}` : ""}</td>
                  <td>{t.changedFiles.length > 0 || t.files.length > 0 ? <button type="button" className="rn-link" onClick={() => onOpenChanges(t.id)}>Changes</button> : null}</td>
                </tr>
                </Fragment>
              );
            })}
          </tbody>
        </table>
      )}
      {run.tasks.filter((t) => hasLadder(t) || t.rounds.some((r) => r.findings.length > 0 || r.axes)).map((t) => (
        <section key={t.id} className="rn-task-more" data-task-more={t.id} aria-label={`What ${t.id} reached and its findings`}>
          <h4><span className="rn-id">{t.id}</span> {t.title}</h4>
          <TaskLadder task={t} />
          <TaskFindings run={run} task={t} onChanged={onChanged} onError={onError} />
        </section>
      ))}
      {run.tasks.filter((t) => t.state === "needs_owner").map((t) => (
        <Decision key={t.id} run={run} task={t} onError={onError} onChanged={onChanged} />
      ))}
    </div>
  );
}
