// `GET /api/coders`: the tools and the profiles, for the page "Coding agents" and the profile select of "Limits and worktrees".
import { useLoad } from "../useLoad";
import { codersApi } from "./api";

export function useCoders() {
  return useLoad(codersApi.list, []);
}
