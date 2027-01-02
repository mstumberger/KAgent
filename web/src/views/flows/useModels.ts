// The models a step may name, as the Workflows settings offer them.
import { useEffect, useState } from "react";
import { api } from "../../api";
import type { PickerModel } from "../../picker";
import { withRoutes, type RouteListed } from "../../routes";

export function useModels(): PickerModel[] {
  const [models, setModels] = useState<PickerModel[]>([]);
  useEffect(() => {
    let open = true;
    api.get<{ chat?: PickerModel[]; routes?: RouteListed[] }>("/api/models").then(
      (m) => {
        if (open) setModels(withRoutes(m.chat ?? [], m.routes, "chat"));
      },
      () => {},
    );
    return () => {
      open = false;
    };
  }, []);
  return models;
}
