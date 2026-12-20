// "New run" as steps (training.md section 15): area and sources; the teacher and its budget; the student and the name; when; a summary and Start.
import { useEffect, useState } from "react";
import ChooserField from "../../components/chooser/ChooserField";
import type { PickerModel } from "../../picker";
import { Badge, Field, GroupCard, Row } from "../ui";
import { minutes, trainingApi, type Estimate, type Overview, type RunConfig, type RunView, type TeacherInfo } from "./api";
import { defaults } from "./presets";
import Sources, { Confirmations, confirmed, SourcesSummary } from "./Sources";
import Select from "../Select";

const STEPS = ["Area and sources", "Teacher and budget", "Student and name", "When", "Summary"];
const NAME = /^[a-z0-9][a-z0-9._-]{1,40}$/;
const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

const num = (t: string): number | null => (t.trim() === "" ? null : Number(t));

export default function NewRun({ view, models, preset, onStarted, onCancel }: { view: Overview; models: PickerModel[]; preset?: RunConfig; onStarted: (run: RunView) => void; onCancel: () => void }) {
  const [cfg, setCfg] = useState<RunConfig>(() => preset ?? defaults(view));
  const [step, setStep] = useState(preset ? (preset.teacher ? 4 : 1) : 0);
  const [teacher, setTeacher] = useState<TeacherInfo | null>(null);
  const [teacherError, setTeacherError] = useState<string | null>(null);
  const [estimated, setEstimated] = useState<{ key: string; value: Estimate } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const set = (patch: Partial<RunConfig>) => setCfg((c) => ({ ...c, ...patch }));
  const setBudget = (patch: Partial<RunConfig["budget"]>) => setCfg((c) => ({ ...c, budget: { ...c.budget, ...patch } }));

  useEffect(() => {
    if (!cfg.teacher) return;
    let open = true;
    trainingApi
      .teacher(cfg.teacher)
      .then((t) => {
        if (open) {
          setTeacher(t);
          setTeacherError(null);
        }
      })
      .catch((e: unknown) => {
        if (open) {
          setTeacher(null);
          setTeacherError(reason(e));
        }
      });
    return () => {
      open = false;
    };
  }, [cfg.teacher]);

  const last = step === STEPS.length - 1;
  const key = JSON.stringify(cfg);
  const est = estimated?.key === key ? estimated.value : null;
  useEffect(() => {
    if (!last || !cfg.teacher || !cfg.student) return;
    let open = true;
    trainingApi
      .estimate(cfg)
      .then((e) => {
        if (open) setEstimated({ key, value: e });
      })
      .catch((e: unknown) => {
        if (open) setError(reason(e));
      });
    return () => {
      open = false;
    };
  }, [last, cfg, key]);

  const nameOk = NAME.test(cfg.name);
  const budgetOk = cfg.budget.samples >= (cfg.tryPipeline ? 20 : 10) && cfg.budget.samples <= (cfg.tryPipeline ? 20 : 20000) && cfg.budget.requestsPerMinute >= 1 && cfg.budget.concurrency >= 1 && cfg.budget.concurrency <= 8;
  const unconfirmed = !confirmed(cfg, teacher);
  const ready = [true, !!cfg.teacher && !!teacher && budgetOk, !!cfg.student && nameOk, true, !!est && est.problems.length === 0 && !unconfirmed];
  const start = () => {
    setBusy(true);
    setError(null);
    trainingApi
      .start(cfg)
      .then((r) => {
        onStarted(r.run);
      })
      .catch((e: unknown) => {
        setError(reason(e));
        setBusy(false);
      });
  };
  const students = view.students;
  const picked = students.find((s) => s.student.id === cfg.student);

  return (
    <div className="tr-new" data-testid="new-run">
      <ol className="tr-steps" aria-label="Steps">
        {STEPS.map((s, i) => (
          <li key={s} className={i === step ? "on" : i < step ? "done" : ""} aria-current={i === step ? "step" : undefined}>
            <span>{i + 1}</span> {s}
          </li>
        ))}
      </ol>

      {step === 0 && (
        <GroupCard title="Area and sources" description="What the teacher is asked to write, and where the tasks come from.">
          <Field label="Area" hint="One taxonomy is shipped. Another language adds a file and a checker, not a rewrite.">
            <Select aria-label="Area" value={cfg.language} onChange={() => undefined}>
              <option value="rust">Rust</option>
            </Select>
          </Field>
          <label className="tr-check">
            <input type="checkbox" checked readOnly aria-label="Shipped taxonomy" /> The shipped taxonomy of Rust: {view.taxonomy?.concepts.length ?? 0} concepts x {view.taxonomy?.taskTypes.length ?? 0} task types x {view.taxonomy?.difficulties.length ?? 0} difficulties x {view.taxonomy?.domains ?? 0} domains, drawn so the data is spread out.
          </label>
          <Sources cfg={cfg} set={set} teacher={teacher} />
          <p className="hint">About 15 % of the concepts are kept back as the held-out set that the training never sees.</p>
        </GroupCard>
      )}

      {step === 1 && (
        <GroupCard title="Teacher and budget" description="Any model KAgent can call writes the samples. A run can never spend more than its budget.">
          <Row label="Teacher" hint={view.settings.defaultTeacher ? "Your default teacher is chosen first." : "Set a default teacher below the list of runs, or choose one per run."}>
            <ChooserField ariaLabel="Teacher" models={models} value={cfg.teacher} none={{ label: "(choose a teacher)" }} keptHint={() => "not in the list"} onChange={(teacher) => set({ teacher, code: cfg.code.map((f) => ({ ...f, sendToTeacher: null })) })} />
          </Row>
          {teacherError && <p className="ui-inline-bad">{teacherError}</p>}
          {teacher && (
            <div className="tr-cell" data-testid="teacher-info">
              <Badge tone={teacher.teacher.local ? "ok" : "neutral"}>{teacher.teacher.local ? "local" : "hosted"}</Badge>
              <Badge tone={teacher.teacher.tools ? "ok" : "warn"}>{teacher.teacher.tools ? "answers as a tool call" : "answers as JSON, one repair pass"}</Badge>
              {!teacher.teacher.local && <Badge tone={teacher.priced ? "ok" : "warn"}>{teacher.priced ? "price listed" : "no listed price"}</Badge>}
            </div>
          )}
          {teacher?.terms && (
            <p className="tr-terms" data-testid="terms">
              {teacher.terms}
            </p>
          )}
          <Confirmations cfg={cfg} set={set} teacher={teacher} />
          <div className="tr-grid">
            <Field label="Samples" hint="How many to keep (10 to 20000).">
              <input type="number" aria-label="Samples" min={10} max={20000} value={cfg.budget.samples} disabled={cfg.tryPipeline} onChange={(e) => setBudget({ samples: Number(e.target.value) })} />
            </Field>
            <Field label="Dollar cap" hint={teacher && !teacher.teacher.local && !teacher.priced ? "This teacher has no listed price: use a cap on requests." : "Empty: none."}>
              <input type="number" aria-label="Dollar cap" min={0} step={0.5} value={cfg.budget.maxUsd ?? ""} disabled={!!teacher && !teacher.teacher.local && !teacher.priced} onChange={(e) => setBudget({ maxUsd: num(e.target.value) })} />
            </Field>
            <Field label="Request cap" hint={teacher && !teacher.teacher.local ? "A hosted teacher needs this or a dollar cap." : "Empty: none."}>
              <input type="number" aria-label="Request cap" min={1} value={cfg.budget.maxRequests ?? ""} onChange={(e) => setBudget({ maxRequests: num(e.target.value) })} />
            </Field>
            <Field label="Requests per minute" hint="1 to 600.">
              <input type="number" aria-label="Requests per minute" min={1} max={600} value={cfg.budget.requestsPerMinute} onChange={(e) => setBudget({ requestsPerMinute: Number(e.target.value) })} />
            </Field>
            <Field label="At once" hint="1 to 8.">
              <input type="number" aria-label="Requests at once" min={1} max={8} value={cfg.budget.concurrency} onChange={(e) => setBudget({ concurrency: Number(e.target.value) })} />
            </Field>
          </div>
        </GroupCard>
      )}

      {step === 2 && (
        <GroupCard title="Student and destination" description="The model that is trained, from the bases this machine can train.">
          <div className="tr-students" role="radiogroup" aria-label="Student">
            {students.map((s) => (
              <label key={s.student.id} className={`tr-student${s.offered ? "" : " off"}`} data-id={s.student.id} data-fit={s.fit}>
                <input type="radio" name="student" disabled={!s.offered} checked={cfg.student === s.student.id} onChange={() => set({ student: s.student.id })} />
                <span className="tr-student-name">{s.student.name}</span>
                <Badge tone={s.fit === "fits" ? "ok" : s.fit === "tight" ? "warn" : "bad"}>{s.fit === "fits" ? "fits" : s.fit === "tight" ? "tight" : s.fit === "tooBig" ? "too big" : "no card"}</Badge>
                <span className="hint">
                  needs about {(s.student.needMb / 1024).toFixed(1)} GB. {s.fitNote || s.student.note}
                </span>
              </label>
            ))}
          </div>
          <Field label="Name of the new model" hint={`Lower case letters, digits, . _ -. It becomes ${cfg.name || "name"}-v1, and v2 on the next run with the same name.`}>
            <input aria-label="Name of the new model" value={cfg.name} onChange={(e) => set({ name: e.target.value })} aria-invalid={!nameOk} />
          </Field>
          {!nameOk && <p className="ui-inline-bad">Use 2 to 41 lower case letters, digits, . _ - and start with a letter or a digit.</p>}
        </GroupCard>
      )}

      {step === 3 && (
        <GroupCard title="When" description="Training holds the graphics card for hours.">
          <label className="tr-check">
            <input type="radio" name="when" checked={cfg.when === "window"} onChange={() => set({ when: "window" })} /> In the night window ({view.window.from} to {view.window.to}), and only when no local model is loaded
          </label>
          <label className="tr-check">
            <input type="radio" name="when" checked={cfg.when === "now"} onChange={() => set({ when: "now" })} /> Now (ignores the window; still waits while a local model is loaded)
          </label>
          <p className="hint">Either way it stops at the next checkpoint when you start using the card, and goes on when the card is free.</p>
        </GroupCard>
      )}

      {step === 4 && (
        <GroupCard title="Summary" description="Nothing starts until you press Start.">
          <dl className="tr-summary" data-testid="summary">
            <dt>Run</dt>
            <dd>{cfg.name}-v? {cfg.tryPipeline ? "(a try of the pipeline: never offered)" : ""}</dd>
            <dt>Teacher</dt>
            <dd>{teacher?.teacher.name ?? (cfg.teacher || "none chosen")}</dd>
            <dt>Samples</dt>
            <dd>
              {cfg.budget.samples}, at most {cfg.budget.maxRequests ?? "unlimited"} requests{cfg.budget.maxUsd != null ? `, at most $${cfg.budget.maxUsd}` : ""}, {cfg.budget.requestsPerMinute} a minute
            </dd>
            <dt>Student</dt>
            <dd>{picked?.student.name ?? (cfg.student || "none chosen")}</dd>
            <SourcesSummary cfg={cfg} teacher={teacher} />
            <dt>When</dt>
            <dd>{cfg.when === "now" ? "now" : `the night window, ${view.window.from} to ${view.window.to}`}</dd>
            <dt>Estimate</dt>
            <dd data-testid="estimate">
              {est ? (
                <>
                  about {minutes(est.estimate.minutes.total)}; {est.estimate.costUsd === null ? "cost unknown (no listed price)" : est.estimate.costUsd === 0 ? "no cost (a local teacher)" : `about $${est.estimate.costUsd.toFixed(2)}`}; {est.estimate.diskGb} GB of disk; {est.estimate.requests} requests
                </>
              ) : (
                "calculating..."
              )}
            </dd>
          </dl>
          {est?.terms && <p className="tr-terms">{est.terms}</p>}
          {unconfirmed && (
            <p className="ui-inline-bad" data-testid="problem">
              The teacher is not on this machine: confirm each folder of your code at the teacher step, or choose a teacher on this machine.
            </p>
          )}
          {est?.problems.map((p) => (
            <p key={p} className="ui-inline-bad" data-testid="problem">
              {p}
            </p>
          ))}
          {est?.estimate.notes.map((n) => (
            <p key={n} className="hint">
              {n}
            </p>
          ))}
        </GroupCard>
      )}

      {error && <p className="ui-inline-bad">{error}</p>}
      <div className="row tr-nav">
        <button onClick={onCancel}>Cancel</button>
        {step > 0 && (
          <button
            onClick={() => {
              setStep(step - 1);
            }}
          >
            Back
          </button>
        )}
        {!last && (
          <button
            className="primary"
            disabled={!ready[step]}
            onClick={() => {
              setStep(step + 1);
            }}
          >
            Next
          </button>
        )}
        {last && (
          <button className="primary" disabled={!ready[step] || busy} onClick={start}>
            Start
          </button>
        )}
      </div>
    </div>
  );
}
