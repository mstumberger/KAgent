// The changes of the Map as commands that can be undone (flow-canvas.md section 12): each calls the route of the daemon, and its
// undo the opposite one. A trigger made again has a new id; `now` follows it.
import { workflowsApi, type Schedule, type ScheduleBody } from "../../settings/workflows/api";
import { triggersApi, type Trigger, type TriggerBody } from "../../settings/workflows/triggersApi";

export interface Command {
  label: string;
  undo: () => Promise<void>;
  redo: () => Promise<void>;
}

const renamed = new Map<string, string>();
const now = (id: string): string => (renamed.has(id) ? now(renamed.get(id)!) : id);

export const scheduleBody = (s: Schedule): ScheduleBody => ({ schedule: s.scheduleText, goal: s.goal, project: s.project, enabled: s.enabled, ...(s.policy ? { policy: s.policy } : {}) });

export async function setSchedule(workflow: string, body: ScheduleBody | null) {
  if (body) await workflowsApi.putSchedule(workflow, body);
  else await workflowsApi.removeSchedule(workflow);
}

export const scheduleCommand = (workflow: string, before: ScheduleBody | null, after: ScheduleBody | null): Command => ({
  label: `schedule of ${workflow}`,
  undo: () => setSchedule(workflow, before),
  redo: () => setSchedule(workflow, after),
});

const bodyOf = (t: Trigger): TriggerBody => ({ name: t.name, workflow: t.workflow, definitionHash: "", project: t.project, goal: t.goal, source: t.source, policy: t.policy, onApproval: t.onApproval });

async function make(oldId: string, body: TriggerBody) {
  const made = await triggersApi.create(body);
  renamed.set(now(oldId), made.id);
  return made;
}

export const createdCommand = (id: string, body: TriggerBody): Command => ({
  label: `trigger ${body.name}`,
  undo: () => triggersApi.remove(now(id)),
  redo: async () => {
    await make(id, body);
  },
});

/** Delete a trigger. Making it again approves only what was approved: the daemon refuses another hash (409), and it is switched on
 * only when it was on, nothing had changed since its approval and the permission mode is the same. */
export async function deleteTrigger(t: Trigger, hash: string, mode: string): Promise<Command> {
  await triggersApi.remove(t.id);
  const restore = async () => {
    const made = await make(t.id, { ...bodyOf(t), definitionHash: hash });
    const asBefore = t.enabled && !t.definitionChanged && !t.problem && (await triggersApi.list()).permissionMode === mode;
    if (asBefore) await triggersApi.update(made.id, { enabled: true });
  };
  return { label: `delete ${t.name}`, undo: restore, redo: () => triggersApi.remove(now(t.id)) };
}

export function updateCommand(label: string, id: string, before: Partial<TriggerBody> & { enabled?: boolean }, after: Partial<TriggerBody> & { enabled?: boolean }): Command {
  const put = async (body: Partial<TriggerBody> & { enabled?: boolean }) => {
    await triggersApi.update(now(id), body);
  };
  return { label, undo: () => put(before), redo: () => put(after) };
}

/** What puts a changed trigger back: its fields of before; a workflow or folder that differs needs the hash of the workflow now. */
export async function editedCommand(before: Trigger, after: Trigger): Promise<Command> {
  const fields = (t: Trigger, other: Trigger) => {
    const { workflow, project, definitionHash: _, ...rest } = bodyOf(t);
    return t.workflow === other.workflow && t.project === other.project ? () => Promise.resolve(rest) : async () => ({ ...rest, workflow, project, definitionHash: (await triggersApi.list()).workflows.find((w) => w.name === workflow)?.hash ?? "" });
  };
  const back = fields(before, after);
  const forth = fields(after, before);
  return {
    label: `change ${after.name}`,
    undo: async () => void (await triggersApi.update(now(before.id), await back())),
    redo: async () => void (await triggersApi.update(now(after.id), await forth())),
  };
}
