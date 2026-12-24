// Training (training.md section 15): distill a skill into a local model. The runs, "New run" as steps, a run's page; the sandbox, the
// environment and the night window above. Nothing starts without a click here.
import { useCallback, useEffect, useState } from "react";
import ChooserField from "../../components/chooser/ChooserField";
import { api } from "../../api";
import type { PickerModel } from "../../picker";
import type { SectionProps } from "../registry";
import { GroupCard, Row, SectionPage } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import HubDataset from "../training/HubDataset";
import Machine from "../training/Machine";
import NewRun from "../training/NewRun";
import { pipelineTry } from "../training/presets";
import RunPage from "../training/RunPage";
import SourceSettings from "../training/SourceSettings";
import Runs from "../training/Runs";
import { trainingApi, type Overview, type RunConfig } from "../training/api";
import "../training/training.css";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
type Mode = { kind: "list" } | { kind: "new"; preset?: RunConfig } | { kind: "run"; id: string };

export default function Training({ title, description }: SectionProps) {
  const { save } = useSettingPatch();
  const [view, setView] = useState<Overview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [models, setModels] = useState<PickerModel[]>([]);
  const [mode, setMode] = useState<Mode>({ kind: "list" });

  const read = useCallback(() => {
    trainingApi
      .overview()
      .then((v) => {
        setView(v);
        setError(null);
      })
      .catch((e: unknown) => {
        setError(reason(e));
      });
  }, []);
  useEffect(() => {
    read();
    void api.get<Record<string, PickerModel[]>>("/api/models").then((m) => setModels(m.chat ?? [])).catch(() => undefined);
  }, [read]);
  // While a run goes, or the environment is being made, the page reads again.
  const busy = !!view && (view.going !== null || view.env.state === "running");
  useEffect(() => {
    if (!busy) return;
    const t = setInterval(read, 3000);
    return () => {
      clearInterval(t);
    };
  }, [busy, read]);

  return (
    <SectionPage title={title} description={description} wide>
      {error && <p className="ui-inline-bad" data-testid="load-error">{error}</p>}
      {!view && !error && <p className="hint">Reading the machine...</p>}
      {view && mode.kind === "list" && (
        <>
          <GroupCard title="Runs" description="A run has a teacher write many small tasks, keeps only those that compile and pass their tests, trains a local model on them when the card is free, and offers it only if it beats its base.">
            <div className="row">
              <button className="primary" onClick={() => setMode({ kind: "new" })}>
                New run
              </button>
              <button onClick={() => setMode({ kind: "new", preset: pipelineTry(view) })} title="20 samples, the smallest base: every step once, never offered">
                Try the pipeline
              </button>
              {view.going && <span className="hint">One run goes now: one at a time.</span>}
            </div>
            <Runs runs={view.runs} onOpen={(id) => setMode({ kind: "run", id })} />
          </GroupCard>
          <HubDataset />
          <GroupCard title="Default teacher" description="A new run starts with this teacher; each run can choose another.">
            <Row label="Default teacher" hint="Any chat model of any provider, or a local one.">
              <ChooserField ariaLabel="Default teacher" models={models} value={view.settings.defaultTeacher} none={{ label: "(none: choose per run)" }} keptHint={() => "not in the list"} onChange={(value) => void save("training", { defaultTeacher: value }).then(read)} />
            </Row>
          </GroupCard>
          <SourceSettings view={view} onChange={read} />
          <Machine view={view} onChange={read} />
        </>
      )}
      {view && mode.kind === "new" && (
        <NewRun
          view={view}
          models={models}
          preset={mode.preset}
          onCancel={() => setMode({ kind: "list" })}
          onStarted={(run) => {
            read();
            setMode({ kind: "run", id: run.id });
          }}
        />
      )}
      {view && mode.kind === "run" && (
        <RunPage
          id={mode.id}
          onBack={() => {
            read();
            setMode({ kind: "list" });
          }}
          onChanged={read}
        />
      )}
    </SectionPage>
  );
}
