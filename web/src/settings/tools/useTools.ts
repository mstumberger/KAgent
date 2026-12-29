// The tools of `GET /api/tools` with their contracts and whether their group is on, for the pages "Tool groups" and "All tools".
import { api, type ToolView } from "../../api";
import { useLoad } from "../useLoad";

export function useTools() {
  return useLoad(() => api.get<{ tools: ToolView[] }>("/api/tools").then((r) => r.tools), []);
}
