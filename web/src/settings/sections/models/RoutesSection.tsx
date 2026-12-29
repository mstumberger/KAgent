// Models -> Routes (ui-settings.md section 29). The routes are read again after a change of one; the models and the providers
// (the choosers and the key names) are read once.
import { api } from "../../../api";
import type { PickerModel } from "../../../picker";
import type { RouteView } from "../../../routes";
import CardState from "../../form/CardState";
import type { SectionProps } from "../../registry";
import { SectionPage } from "../../ui";
import { useLoad } from "../../useLoad";
import RoutesCard from "./RoutesCard";
import { readProviders } from "./useProviders";

export default function RoutesSection({ title, description }: SectionProps) {
  const routes = useLoad(() => api.get<{ routes?: RouteView[] }>("/api/routes").then((r) => r.routes ?? []), []);
  const lists = useLoad(async () => {
    const [models, providers] = await Promise.all([api.get<{ chat?: PickerModel[] }>("/api/models"), readProviders()]);
    return { chat: models.chat ?? [], providers };
  }, []);
  const both = {
    data: routes.data && lists.data,
    error: routes.error || lists.error,
    loading: routes.loading || lists.loading,
    reload: () => {
      routes.reload();
      lists.reload();
    },
  };
  return (
    <SectionPage title={title} description={description}>
      <CardState load={both}>{routes.data && lists.data && <RoutesCard routes={routes.data} chat={lists.data.chat} providers={lists.data.providers} reload={routes.reload} />}</CardState>
    </SectionPage>
  );
}
