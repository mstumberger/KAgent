// Settings -> Models -> Ollama (ui-settings.md section 30): whether it runs, its models, and the move out of its store.
import CardState from "../form/CardState";
import MigrateOllama from "../local-models/MigrateOllama";
import OllamaModels from "../local-models/OllamaModels";
import { useAct } from "../local-models/useAct";
import { useMachine } from "../local-models/useMachine";
import { useOllamaActions } from "../local-models/useOllamaActions";
import StatusCard from "../parts/StatusCard";
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import "../local-models/local-models.css";

export default function Ollama({ title, description }: SectionProps) {
  const { view, load } = useMachine();
  const { busy, act } = useAct(load.reload);
  const { actions, dialogs } = useOllamaActions(busy, act);
  const ollama = view?.ollama ?? null;
  const again = (
    <button type="button" disabled={busy} aria-busy={load.loading} onClick={load.reload}>
      Check again
    </button>
  );
  return (
    <SectionPage title={title} description={description}>
      <CardState load={load}>
        {ollama && (
          <StatusCard
            title="Ollama"
            state={ollama.reachable ? { label: `Running${ollama.version ? ` ${ollama.version}` : ""}`, tone: "ok" } : { label: "Not running", tone: "neutral" }}
            text={ollama.reachable ? undefined : "Ollama is not running. Models registered with Ollama run in it; the models in your folder run in llama.cpp without it. KAgent does not install either."}
            facts={[{ label: "Address", value: <code>{ollama.baseUrl}</code> }]}
            action={again}
          >
            {!ollama.reachable && (
              <div className="lm-help">
                <p>
                  Nothing answered at <code>{ollama.baseUrl}</code>. Start Ollama, then press Check again:
                </p>
                <pre>systemctl start ollama{"\n"}# or, in a terminal:{"\n"}ollama serve</pre>
                <p className="hint">Not installed yet? Get it from ollama.com and follow its steps for your system. KAgent only downloads models, and only when you press Download.</p>
              </div>
            )}
          </StatusCard>
        )}
        {view && ollama?.reachable && <OllamaModels view={view} actions={actions} />}
      </CardState>
      <MigrateOllama />
      {dialogs}
    </SectionPage>
  );
}
