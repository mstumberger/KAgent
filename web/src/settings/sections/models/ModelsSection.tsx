// The page Providers, with the cards of the other jobs under its list.
import { useEffect, useState } from "react";
import { api, type ProviderView } from "../../../api";
import type { PickerModel } from "../../../picker";
import type { RouteListed, RouteView } from "../../../routes";
import type { SectionProps } from "../../registry";
import Defaults from "./Defaults";
import MediaCard from "./MediaCard";
import ProvidersSection from "./ProvidersSection";
import RecipesCard from "./RecipesCard";
import RoutesCard from "./RoutesCard";

function Lower() {
  const [providers, setProviders] = useState<ProviderView[]>([]);
  const [chat, setChat] = useState<PickerModel[]>([]);
  const [image, setImage] = useState<PickerModel[]>([]);
  const [video, setVideo] = useState<PickerModel[]>([]);
  const [music, setMusic] = useState<PickerModel[]>([]);
  const [decision, setDecision] = useState<PickerModel[]>([]);
  const [listed, setListed] = useState<RouteListed[]>([]);
  const [routes, setRoutes] = useState<RouteView[]>([]);
  const [round, setRound] = useState(0);
  // Everything is read again when `round` moves: after a provider changed.
  useEffect(() => {
    void api.get<{ chat?: PickerModel[]; image?: PickerModel[]; video?: PickerModel[]; music?: PickerModel[]; decision?: PickerModel[]; routes?: RouteListed[] }>("/api/models").then((m) => {
      setChat(m.chat ?? []);
      setImage(m.image ?? []);
      setVideo(m.video ?? []);
      setMusic(m.music ?? []);
      setDecision(m.decision ?? []);
      setListed(m.routes ?? []);
    });
    void api.get<{ routes: RouteView[] }>("/api/routes").then((r) => setRoutes(r.routes ?? []), () => setRoutes([]));
    void api.get<{ providers: ProviderView[] }>("/api/providers").then((p) => {
      setProviders(p.providers);
    });
  }, [round]);
  const reload = () => setRound((n) => n + 1);


  return (
    <>
      <Defaults chat={chat} image={image} video={video} music={music} decision={decision} providers={providers} routes={listed} />
      <MediaCard />
      <RecipesCard />
      <RoutesCard routes={routes} chat={chat} providers={providers} reload={reload} />
    </>
  );
}

export default function ModelsSection(props: SectionProps) {
  return <ProvidersSection {...props} below={<Lower />} />;
}
