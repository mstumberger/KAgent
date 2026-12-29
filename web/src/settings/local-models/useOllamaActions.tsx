// What the menu of a model in Ollama does, with the dialogs it opens: Remove asks first, Usage is the dialog of the Models page.
import { useState, type ReactNode } from "react";
import type { ModelRow, ProviderView } from "../../api";
import { setPlace, setSection } from "../../store";
import ModelUsageDialog from "../sections/models/ModelUsageDialog";
import { sameModel } from "../sections/models/present";
import { readProviders } from "../sections/models/useProviders";
import { Confirm } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { localModelsApi, type Recommended } from "./api";
import type { OllamaActions } from "./OllamaMenu";

type Act = (what: string, run: () => Promise<unknown>, done?: string) => Promise<void>;

const SET = { visionModel: "Vision model set", chatModel: "Brain set", fallbackModel: "Fallback set" };

export function useOllamaActions(busy: boolean, act: Act): { actions: OllamaActions; dialogs: ReactNode } {
  const { save, report } = useSettingPatch();
  const [removing, setRemoving] = useState<Recommended | null>(null);
  const [usage, setUsage] = useState<{ p: ProviderView; model: ModelRow } | null>(null);

  /** `provider::model`: the provider's row is read on the click, and the dialog opens when it has the model. */
  const openUsage = async (ref: string) => {
    const [providerId, ...rest] = ref.split("::");
    try {
      const p = (await readProviders()).find((x) => x.id === providerId);
      const model = p?.models.find((x) => sameModel(x.id, rest.join("::")));
      if (p && model) setUsage({ p, model });
      else report("Usage: this model is not in Settings -> Models", true);
    } catch (e) {
      report(`Usage failed: ${e instanceof Error ? e.message : String(e)}`, true);
    }
  };

  const actions: OllamaActions = {
    busy,
    use: (setting, ref) => void act("Saving", async () => void (await save(setting, ref)), SET[setting]),
    addToModels: (id) => void act("Download", () => localModelsApi.pull(id)),
    remove: (m) => setRemoving(m),
    usage: (ref) => void openUsage(ref),
  };

  const dialogs = (
    <>
      {removing && (
        <Confirm
          title={`Remove ${removing.name}?`}
          body={`${removing.name} is deleted from this machine (${removing.id}). You can download it again later.`}
          confirmLabel="Remove"
          danger
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const id = removing.id;
            setRemoving(null);
            void act("Remove", () => localModelsApi.remove(id), `${removing.name} removed`);
          }}
        />
      )}
      {usage && (
        <ModelUsageDialog
          p={usage.p}
          model={usage.model}
          onClose={() => setUsage(null)}
          onSetPrice={() => {
            const id = usage.p.id;
            setUsage(null);
            setSection("models");
            setPlace(id);
          }}
        />
      )}
    </>
  );
  return { actions, dialogs };
}
