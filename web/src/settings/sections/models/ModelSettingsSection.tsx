// Models -> Model settings (ui-settings.md section 29): which model does which job. It reads the model lists and the providers;
// a pick is a setting, so nothing is read again after it.
import { api } from "../../../api";
import type { PickerModel } from "../../../picker";
import type { RouteListed } from "../../../routes";
import CardState from "../../form/CardState";
import type { SectionProps } from "../../registry";
import { SectionPage } from "../../ui";
import { useLoad } from "../../useLoad";
import Defaults from "./Defaults";
import { readProviders } from "./useProviders";

type Lists = { chat?: PickerModel[]; image?: PickerModel[]; video?: PickerModel[]; music?: PickerModel[]; decision?: PickerModel[]; routes?: RouteListed[] };

export default function ModelSettingsSection({ title, description }: SectionProps) {
  const load = useLoad(async () => {
    const [models, providers] = await Promise.all([api.get<Lists>("/api/models"), readProviders()]);
    return { models, providers };
  }, []);
  return (
    <SectionPage title={title} description={description}>
      <CardState load={load}>
        {load.data && (
          <Defaults
            chat={load.data.models.chat ?? []}
            image={load.data.models.image}
            video={load.data.models.video}
            music={load.data.models.music}
            decision={load.data.models.decision}
            providers={load.data.providers}
            routes={load.data.models.routes}
          />
        )}
      </CardState>
    </SectionPage>
  );
}
