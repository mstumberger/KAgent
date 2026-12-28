// The runs routes (workflows.md section 6, api.md section 13): the types and the client.
import { api, ApiError } from "../../api";
import type { Diff } from "../../components/diff/model";
import type { Choice, Limits, RunRow } from "./apiTypes";
import type { Exported, NewRun, PinsFull, Run, TaskEdit, WorkflowInfo } from "./apiTypesRun";

export * from "./apiTypes";
export * from "./apiTypesRun";

const enc = encodeURIComponent;

export const runsApi = {
  workflows: () => api.get<{ workflows: WorkflowInfo[]; invalid: { file: string; reason: string }[] }>("/api/workflows"),
  list: () => api.get<{ runs: RunRow[] }>("/api/runs"),
  get: (id: string) => api.get<Run>(`/api/runs/${enc(id)}`),
  start: (body: NewRun) => api.post<Run>("/api/runs", body),
  /** Re-run with the same pins (workflows.md section 28): a new run from the recorded versions. */
  /** Protect more paths of a run that goes on (workflows.md section 31); there is no way back. */
  protect: (id: string, patterns: string[]) => api.post<Run>(`/api/runs/${enc(id)}/protect`, { patterns }),
  rerun: (id: string) => api.post<Run>(`/api/runs/${enc(id)}/rerun`, {}),
  pins: (id: string) => api.get<PinsFull>(`/api/runs/${enc(id)}/pins`),
  /** Export (workflows.md section 33): the daemon writes the archive on its machine and says where. */
  exportRun: (id: string) => api.post<Exported>(`/api/runs/${enc(id)}/export`, {}),
  stop: (id: string) => api.post<Run>(`/api/runs/${enc(id)}/stop`, {}),
  pause: (id: string) => api.post<Run>(`/api/runs/${enc(id)}/pause`, {}),
  resume: (id: string) => api.post<Run>(`/api/runs/${enc(id)}/continue`, {}),
  approve: (id: string, tasks?: TaskEdit[]) => api.post<Run>(`/api/runs/${enc(id)}/plan`, { action: "approve", ...(tasks ? { tasks } : {}) }),
  reject: (id: string, reason: string) => api.post<Run>(`/api/runs/${enc(id)}/plan`, { action: "reject", reason }),
  /** Reassign (workflows.md section 26.6): the owner gives a task of a team to another member. */
  assign: (id: string, task: string, member: string) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/assign`, { member }),
  retry: (id: string, task: string) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/retry`, {}),
  reopen: (id: string, task: string, finding: string) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/findings/${enc(finding)}/reopen`, {}),
  continueTask: (id: string, task: string) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/continue`, {}),
  cleanup: (id: string) => api.post<{ removed: { task: string; path: string }[]; kept: { task: string; path: string; why: string }[] }>(`/api/runs/${enc(id)}/worktrees/cleanup`, {}),
  approveChecks: (id: string, hashes: string[]) => api.post<Run>(`/api/runs/${enc(id)}/checks/approve`, { hashes }),
  /** Raise (workflows.md section 17.6): the new limits, for the task or the whole run. */
  raise: (id: string, task: string, body: { scope: "task" | "run" } & Limits) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/budget`, body),
  /** Continue with another model: a new attempt that uses it (and the raise it needs, for a task at its budget). */
  switchModel: (id: string, task: string, body: { model: string } & Limits) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/model`, body),
  decide: (id: string, task: string, choice: Choice) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/decision`, { choice }),
  /** The owner's line comments on a task's diff, as one note to its worker (diff.md section 9). */
  comment: (id: string, task: string, comments: { path: string; line: number; side: "new" | "old"; text: string }[]) => api.post<{ via: "steering" | "mailbox"; id: string; state: string; comments: number }>(`/api/runs/${enc(id)}/tasks/${enc(task)}/comments`, { comments }),
  answer: (id: string, qid: string, text: string) => api.post<Run>(`/api/runs/${enc(id)}/questions/${enc(qid)}/answer`, { text }),
  diff: (id: string, task: string) => api.get<{ project: string; from: string; files: string[]; diff: Diff }>(`/api/runs/${enc(id)}/tasks/${enc(task)}/diff`),
};

export function errorMessage(e: unknown): string {
  return e instanceof ApiError ? e.message : e instanceof Error ? e.message : String(e);
}
