// Settings -> Models -> llama.cpp (ui-settings.md section 30): the runtime KAgent drives itself, the owner's own server and
// "Set up llama.cpp".
import { useCallback, useState } from "react";
import CardState from "../form/CardState";
import { localModelsApi } from "../local-models/api";
import LlamaStatus from "../local-models/LlamaStatus";
import OwnServerRow from "../local-models/OwnServerRow";
import RouterControls, { type ModelsSettings } from "../local-models/RouterControls";
import Setup from "../local-models/Setup";
import type { RuntimeView } from "../local-models/setup-api";
import { useAct } from "../local-models/useAct";
import { useDownloads } from "../local-models/useDownloads";
import { useMachine } from "../local-models/useMachine";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { GroupCard, SectionPage } from "../ui";
import "../local-models/local-models.css";

export default function LlamaCpp({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { view, load } = useMachine();
  const { downloads } = useDownloads();
  const { busy, act } = useAct(load.reload);
  const [build, setBuild] = useState<string | null>(null);
  const onRuntime = useCallback((rt: RuntimeView) => setBuild(rt.active?.tag ?? null), []);
  const llama = view?.runtimes?.llamaServer ?? null;
  const own = llama?.yours ?? null;
  return (
    <SectionPage
      title={title}
      description={description}
      actions={
        <button type="button" disabled={busy} aria-busy={load.loading} onClick={load.reload}>
          Refresh
        </button>
      }
    >
      <CardState load={load}>{llama && <LlamaStatus llama={llama} build={build} />}</CardState>
      {llama?.installed && llama.router && <RouterControls router={llama.router} settings={(settings?.models ?? {}) as ModelsSettings} busy={busy} act={act} />}
      {/* A card for the live load and speed goes here. */}
      {own && (
        <GroupCard title="Your own server">
          <OwnServerRow server={own} busy={busy} onUse={(p) => void act("Use this server", () => localModelsApi.useOwnServer(p), "Added: its models are in Settings -> Models")} />
        </GroupCard>
      )}
      <Setup downloads={downloads} onRuntime={onRuntime} />
    </SectionPage>
  );
}
