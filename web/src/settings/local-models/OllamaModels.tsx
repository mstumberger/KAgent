// The models Ollama has, one line each. What a model can be used for and Remove are in its "..." menu.
import ItemList from "../parts/ItemList";
import ItemRow from "../parts/ItemRow";
import { Badge, GroupCard } from "../ui";
import { size, type LocalModelsView } from "./api";
import OllamaMenu, { type OllamaActions } from "./OllamaMenu";
import { USED } from "./jobs";

export default function OllamaModels({ view, actions }: { view: LocalModelsView; actions: OllamaActions }) {
  return (
    <GroupCard title="Installed models" description="A model that is not on KAgent's list is managed in Settings -> Models.">
      <ItemList label="Models in Ollama" empty="No models are installed in Ollama.">
        {view.installed.map((i) => {
          const m = view.recommended.find((r) => r.engine !== "llama" && r.installed && (r.installedId ?? r.id) === i.id) ?? null;
          return (
            <ItemRow
              key={i.id}
              name={m?.name ?? i.id}
              title={i.id}
              badges={i.usedFor.map((u) => (
                <Badge key={u} tone="neutral">
                  {USED[u] ?? u}
                </Badge>
              ))}
              info={size(i.sizeMb)}
              actions={<OllamaMenu name={m?.name ?? i.id} m={m} modelRef={i.ref} actions={actions} />}
            />
          );
        })}
      </ItemList>
    </GroupCard>
  );
}
