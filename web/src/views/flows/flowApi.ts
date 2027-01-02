// The graph flows of the daemon (flows.md sections 2 and 3.9): the shapes it answers and takes. The daemon's checks are the only
// judge; the page keeps a node as the daemon wrote it and knows its fields only through `node-kinds`.
import { api } from "../../api";

export interface FlowNode {
  id: string;
  kind: string;
  [field: string]: unknown;
}

export interface FlowEdge {
  from: string;
  to: string;
  /** Left out: `ok`. */
  on?: string;
  max_rounds?: number;
}

export interface Limits {
  requests?: number;
  tokens?: number;
  minutes?: number;
}

export interface FlowDefinition {
  name: string;
  description: string;
  budget?: { run?: Limits; task?: Limits; stall?: Record<string, number> };
  nodes: FlowNode[];
  edges: FlowEdge[];
}

export interface FlowRow {
  name: string;
  description: string;
}

export interface FlowList {
  flows: FlowRow[];
  invalid: { file: string; reason: string }[];
}

export interface FieldInfo {
  name: string;
  type: string;
  required: boolean;
  min?: number;
  max?: number;
  values?: string[];
}

export interface KindInfo {
  kind: string;
  fields: FieldInfo[];
  outcomes: string[];
  gives: string[] | null;
}

export interface ToolInfo {
  name: string;
  description: string;
  schema: { properties?: Record<string, { type?: string | string[]; description?: string }>; required?: string[] };
}

export interface NodeKinds {
  kinds: KindInfo[];
  tools: ToolInfo[];
  limits: Record<string, number>;
}

const enc = encodeURIComponent;
const at = (name: string) => `/api/flows/${enc(name)}`;

export const flowsApi = {
  list: () => api.get<FlowList>("/api/flows"),
  kinds: () => api.get<NodeKinds>("/api/flows/node-kinds"),
  get: (name: string) => api.get<{ definition: FlowDefinition }>(at(name)),
  create: (definition: FlowDefinition) => api.post<{ name: string }>("/api/flows", { definition }),
  replace: (name: string, definition: FlowDefinition) => api.put<{ name: string }>(at(name), { definition }),
  check: (name: string, definition: FlowDefinition) => api.post<{ ok: boolean; problem?: string }>(`${at(name)}/check`, { definition }),
  run: (name: string, project: string, goal: string) => api.post<{ id: string }>(`${at(name)}/run`, { project, goal }),
};
