// The provider rule of a project (routes.md section 12): the page's view and the shape of `settings.projectRules`.
import { api } from "../../api";

export type RuleMode = "any" | "localOnly" | "allow";

export interface CoderAllow {
  profile: string;
  sendsTo: string;
}

export interface ProjectRule {
  mode: RuleMode;
  providers?: string[];
  coders?: CoderAllow[];
}

export interface RuleView {
  folder: string;
  rule: ProjectRule | null;
  /** The folder of the rule this folder falls under, when it has none of its own. */
  inherited: string | null;
  text: string | null;
  providers: { id: string; name: string; baseUrl: string; local: boolean; enabled: boolean; allowed: boolean; credentials: { name: string; allowed: boolean }[] }[];
  coders: { profile: string; tool: string; allowed: boolean; sendsTo: string }[];
  /** What the rule does with the project's memories (memory.md section 12.3). */
  memories?: string;
  /** What else of the project follows the rule when another conversation would get it (routes.md section 12.11). */
  follows?: string;
  /** What the rule does at the doors that are not providers (routes.md section 12.12.7). */
  doors?: string;
  notCovered: { what: string; sends: string }[];
  refusedNow: { brain: string | null; workflows: { name: string; refused: { role: string; worker: string; why: string }[] }[] };
}

export const ruleView = (folder: string) => api.get<RuleView>(`/api/project-rules/view?folder=${encodeURIComponent(folder)}`);
