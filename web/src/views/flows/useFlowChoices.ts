// What the fields of a flow's node choose from, besides what `node-kinds` answers: the models and the skills that are on.
import { useEffect, useState } from "react";
import { skillsApi } from "../../skillsApi";
import type { PickerModel } from "../../picker";
import { useModels } from "./useModels";

export function useFlowChoices(): { models: PickerModel[]; skills: string[] } {
  const models = useModels();
  const [skills, setSkills] = useState<string[]>([]);
  useEffect(() => {
    let open = true;
    skillsApi.list().then(
      (list) => {
        if (open) setSkills([...new Set(list.filter((s) => s.enabled && !s.shadowed).map((s) => s.name))]);
      },
      () => {},
    );
    return () => {
      open = false;
    };
  }, []);
  return { models, skills };
}
