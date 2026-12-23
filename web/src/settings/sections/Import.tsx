// Settings -> Import (import.md section 6): the guide that brings the sessions of Claude Code, ZCode and Copilot CLI on this computer into KAgent.
// Found, Choose, Preview, Import. Nothing is read beyond counting until the owner starts, and nothing leaves the machine.
import { useCallback, useEffect, useRef, useState } from "react";
import type { SectionProps } from "../registry";
import { Badge, EmptyState, GroupCard, SectionPage, Toggle } from "../ui";
import Select from "../Select";
import { openSession, showView } from "../../store";
import { importApi, PERIODS, range, size, type Job, type SourceId, type SourceScan } from "../import/api";
import Results from "../import/Results";
import McpOffers from "../import/McpOffers";
import CommandOffers from "../import/CommandOffers";
import InstructionOffers from "../import/InstructionOffers";
import "../import/import.css";

const STEPS = ["Found", "Choose", "Preview", "Import"] as const;
const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function Import({ title, description }: SectionProps) {
  const [step, setStep] = useState(0);
  const [scan, setScan] = useState<SourceScan[] | null>(null);
  const [scanError, setScanError] = useState("");
  const [source, setSource] = useState<SourceId>("claude");
  const [chosen, setChosen] = useState<Record<string, Set<string>>>({});
  const [since, setSince] = useState("30d");
  const [create, setCreate] = useState(false);
  const [job, setJob] = useState<Job | null>(null);
  const [jobError, setJobError] = useState("");
  const timer = useRef<ReturnType<typeof setInterval> | null>(null);

  // Step 1 is counting: it runs when the page opens, and reads no session.
  useEffect(() => {
    let open = true;
    importApi.scan().then(
      (r) => {
        if (!open) return;
        setScan(r.sources);
        const first = r.sources.find((s) => s.found && s.sessions > 0);
        if (first) setSource(first.source);
        // Every folder is chosen to begin with.
        setChosen(Object.fromEntries(r.sources.map((s) => [s.source, new Set(s.projects.map((p) => p.key))])));
      },
      (e: unknown) => {
        if (open) setScanError(why(e));
      },
    );
    return () => {
      open = false;
      if (timer.current) clearInterval(timer.current);
    };
  }, []);

  const current = scan?.find((s) => s.source === source);
  const picked = chosen[source] ?? new Set<string>();
  const toggle = (key: string) => {
    const next = new Set(picked);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    setChosen({ ...chosen, [source]: next });
  };
  const all = (on: boolean) => setChosen({ ...chosen, [source]: new Set(on ? (current?.projects ?? []).map((p) => p.key) : []) });
  const sessionsChosen = (current?.projects ?? []).filter((p) => picked.has(p.key)).reduce((n, p) => n + p.sessions, 0);

  const chosenNow = useRef(chosen);
  useEffect(() => {
    chosenNow.current = chosen;
  }, [chosen]);
  const start = useCallback(
    async (dryRun: boolean) => {
      setJobError("");
      setJob(null);
      if (timer.current) clearInterval(timer.current);
      try {
        const keys = chosenNow.current[source] ?? new Set<string>();
        const projects = (scan?.find((s) => s.source === source)?.projects ?? []).filter((p) => keys.has(p.key));
        const { id } = await importApi.start({ source, since, projects: projects.map((p) => p.key), dryRun, createProjects: create });
        const read = async () => {
          try {
            const next = await importApi.job(id);
            setJob(next);
            if (next.state !== "running" && timer.current) {
              clearInterval(timer.current);
              timer.current = null;
            }
          } catch (e) {
            setJobError(why(e));
            if (timer.current) clearInterval(timer.current);
          }
        };
        void read();
        timer.current = setInterval(() => void read(), 400);
      } catch (e) {
        setJobError(why(e));
      }
    },
    [scan, source, since, create],
  );

  const goPreview = () => {
    setStep(2);
    void start(true);
  };
  const goImport = () => {
    setStep(3);
    void start(false);
  };
  const first = job && !job.dryRun ? job.results.find((r) => r.status === "imported" || r.status === "updated") : undefined;
  const running = job?.state === "running";
  const found = (scan ?? []).filter((s) => s.found && s.sessions > 0);

  return (
    <SectionPage title={title} description={description}>
      <p className="imp-note" role="note">
        Everything here is read on this computer and stays on it. Nothing is sent anywhere. A session is brought in as history: its tool calls are shown as text and never run again, and what it says changes nothing.
      </p>
      <ol className="imp-steps" aria-label="Steps">
        {STEPS.map((s, i) => (
          <li key={s} aria-current={i === step ? "step" : undefined} data-done={i < step}>
            {s}
          </li>
        ))}
      </ol>
      {scanError && (
        <p className="imp-error" role="alert">
          {scanError}
        </p>
      )}
      {step === 0 && (
        <GroupCard title="Found on this computer" description="Counted from the files and the database: no session has been read.">
          {!scan ? (
            <p className="hint">Counting...</p>
          ) : (
            scan.map((s) => (
              <div className="imp-source" key={s.source} data-source={s.source} data-found={s.found && s.sessions > 0}>
                <h3>{s.label}</h3>
                {s.error ? (
                  <p className="imp-error">{s.error}</p>
                ) : !s.found ? (
                  <p className="hint">Not found on this computer.</p>
                ) : (
                  <div className="imp-facts">
                    <span>
                      <b>{s.sessions}</b> sessions
                    </span>
                    <span>{range(s.first, s.last)}</span>
                    <span>{size(s.bytes)}</span>
                    <span>{s.projects.length} folders</span>
                  </div>
                )}
              </div>
            ))
          )}
          {scan && found.length === 0 && <EmptyState title="Nothing to import" hint="No sessions of Claude Code, ZCode or Copilot CLI were found in their usual places." />}
          <div className="imp-actions">
            <button className="primary" type="button" disabled={found.length === 0} onClick={() => setStep(1)}>
              Continue
            </button>
          </div>
        </GroupCard>
      )}
      {step === 1 && (
        <GroupCard title="Choose what to bring in">
          <div className="imp-tabs" role="group" aria-label="Source">
            {found.map((s) => (
              <button key={s.source} type="button" aria-pressed={s.source === source} onClick={() => setSource(s.source)}>
                {s.label}
              </button>
            ))}
          </div>
          <div className="imp-bar">
            <label className="ui-field" style={{ margin: 0 }}>
              <span className="ui-field-label">Period</span>
              <Select aria-label="Period" value={since} onChange={(e) => setSince(e.target.value)}>
                {PERIODS.map((p) => (
                  <option key={p.value} value={p.value}>
                    {p.label}
                  </option>
                ))}
              </Select>
            </label>
            <button type="button" onClick={() => all(true)}>
              Select all
            </button>
            <button type="button" onClick={() => all(false)}>
              Clear
            </button>
          </div>
          <div className="imp-folders" aria-label="Folders">
            {(current?.projects ?? []).map((p) => (
              <label className="imp-folder" key={p.key} data-key={p.key}>
                <input type="checkbox" checked={picked.has(p.key)} aria-label={`Folder ${p.folder}`} onChange={() => toggle(p.key)} />
                <span className="imp-path">{p.folder}{p.exact ? "" : " (as the tool names it)"}</span>
                {p.isProject && <Badge tone="ok">a project</Badge>}
                <span className="imp-meta">
                  {p.sessions} sessions{p.bytes ? `, ${size(p.bytes)}` : ""}, {range(p.first, p.last)}
                </span>
              </label>
            ))}
          </div>
          <label className="ui-toggle-row" style={{ display: "flex", gap: 10, alignItems: "center" }}>
            <Toggle checked={create} title="Make projects of folders that are not projects" onChange={setCreate} />
            <span>Make a project of each folder that is not one yet</span>
          </label>
          <p className="hint">{sessionsChosen} sessions in the chosen folders, within the period only those that changed since then. A folder that does not exist on this computer is imported without a project.</p>
          <div className="imp-actions">
            <button type="button" onClick={() => setStep(0)}>
              Back
            </button>
            <button className="primary" type="button" disabled={picked.size === 0} onClick={goPreview}>
              Preview
            </button>
          </div>
        </GroupCard>
      )}
      {step >= 2 && (
        <GroupCard title={step === 2 ? "Preview" : "Import"} description={step === 2 ? "What an import would do. Nothing is written." : "Importing the chosen sessions. A session already imported is not made twice."}>
          {job ? <Results job={job} /> : <p className="hint">Starting...</p>}
          {jobError && (
            <p className="imp-error" role="alert">
              {jobError}
            </p>
          )}
          <div className="imp-actions">
            {step === 2 && (
              <>
                <button type="button" disabled={running} onClick={() => setStep(1)}>
                  Back
                </button>
                <button className="primary" type="button" disabled={running || !job || job.state !== "done"} onClick={goImport}>
                  Import
                </button>
              </>
            )}
            {step === 3 && (
              <>
                <button type="button" disabled={running} onClick={() => setStep(1)}>
                  Choose again
                </button>
                <button
                  className="primary"
                  type="button"
                  disabled={!first}
                  onClick={() => {
                    if (!first) return;
                    void openSession(first.sessionId).then(() => showView("chat"));
                  }}
                >
                  Open the first imported conversation
                </button>
              </>
            )}
          </div>
        </GroupCard>
      )}
      <CommandOffers />
      <InstructionOffers />
      <McpOffers />
    </SectionPage>
  );
}
