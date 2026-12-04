// The media routes (docs/specs/media.md section 8, api.md): the budgets with what is spent, and the recipes (skills that hold a recipe block).
import { api } from "./api";

/** One window of one currency. Amounts are decimal text (micro-units are the daemon's). */
export interface BudgetWindow {
  limit: string;
  spent: string;
  left: string;
  /** The part of `spent` that is an estimate, not what the provider said it charged. */
  estimated: string;
  over: boolean;
}

export interface BudgetRow {
  currency: string;
  day: BudgetWindow | null;
  month: BudgetWindow | null;
  spentToday: string;
  spentMonth: string;
}

export interface BudgetView {
  budgets: BudgetRow[];
  unpriced: { today: number; month: number };
  day: string;
  month: string;
}

export interface RecipeVariable {
  name: string;
  description: string;
  required: boolean;
  default: string;
}

export interface Recipe {
  tool: "create_image" | "create_audio";
  model: string;
  settings: { size?: string; n?: number; voice?: string };
  template: string;
  variables: RecipeVariable[];
}

export interface RecipeRow {
  name: string;
  description: string;
  source: "user" | "imported" | "bundled";
  enabled: boolean;
  shadowed: boolean;
  recipe: Recipe | null;
  /** Why the block cannot be read; the skill is then an ordinary one. */
  problem: string | null;
}

export interface RecipeRender {
  name: string;
  tool: string;
  prompt: string;
  estimate: { kind: "free" | "priced" | "unknown"; text: string; amount?: string; currency?: string; why?: string } | null;
  budgetLeft: string | null;
}

export const mediaApi = {
  budget: () => api.get<BudgetView>("/api/media/budget"),
  recipes: () => api.get<{ recipes: RecipeRow[] }>("/api/media/recipes").then((r) => r.recipes),
  create: (name: string, description: string, recipe: Recipe) => api.post<RecipeRow>("/api/media/recipes", { name, description, recipe }),
  update: (name: string, description: string, recipe: Recipe) => api.put<RecipeRow>(`/api/media/recipes/${encodeURIComponent(name)}`, { description, recipe }),
  remove: (name: string) => api.del(`/api/media/recipes/${encodeURIComponent(name)}`),
  render: (name: string, variables: Record<string, string>) => api.post<RecipeRender>(`/api/media/recipes/${encodeURIComponent(name)}/render`, { variables }),
};
