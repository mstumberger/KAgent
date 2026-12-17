// The routes of Settings -> Agents (agent-integration.md section 2): the owner makes, changes and revokes the tokens of the agents
// outside KAgent. A token is in the answer of its create only; the list never holds one.
import { api } from "../../api";

/** What a token may do instead of the default: a list that is set replaces the default list. */
export interface TokenAllow {
  read?: string[] | null;
  propose?: string[] | null;
}

export interface AgentToken {
  id: string;
  name: string;
  createdAt: string;
  expiresAt: string | null;
  lastUsedAt: string | null;
  allow: TokenAllow;
}

export interface ProposalView {
  id: string;
  tokenId: string;
  token: string;
  /** The agent's own words: shown as its claim, never as markdown. */
  reason: string;
  state: string;
  via: string | null;
  createdAt: string;
  expiresAt: string;
  requestId: string;
  calls: { tool: string; summary: string; risk: string }[];
}

export interface RecentRequest {
  ts: string;
  tokenId: string;
  token: string;
  route: string;
  status: number;
}

/** A count locked after a flood (agent-integration.md section 3.2): a token that kept running into its limits, or wrong tokens. */
export interface AgentLock {
  /** The token's id, or `wrong` for the count of wrong tokens. */
  tokenId: string;
  name: string;
  until: string;
  secs: number;
  level: number;
  reason: "limits" | "wrong";
}

/** `GET /api/agent-tokens`. */
export interface AgentsView {
  tokens: AgentToken[];
  /** What a token without its own list may do. */
  defaults: { read: string[]; propose: string[] };
  /** What `settings.agents.allow` holds (empty: the built-in default). */
  configured: { read: string[]; propose: string[] };
  /** The groups that can ever be listed. */
  eligible: string[];
  recent: RecentRequest[];
  proposals: ProposalView[];
  /** The locks that hold now. */
  locks?: AgentLock[];
  limits: { requestsPerMinute: number; concurrentCalls: number; answerBytes: number; bytesPerMinute: number };
}

/** `POST /api/agent-tokens`: the token, once. */
export interface MadeToken extends AgentToken {
  token: string;
}

export const agentsApi = {
  view: () => api.get<AgentsView>("/api/agent-tokens"),
  create: (name: string, expiresInDays: number | null) => api.post<MadeToken>("/api/agent-tokens", expiresInDays ? { name, expiresInDays } : { name }),
  allow: (id: string, allow: TokenAllow) => api.put<AgentToken>(`/api/agent-tokens/${encodeURIComponent(id)}`, { allow }),
  revoke: (id: string) => api.del<void>(`/api/agent-tokens/${encodeURIComponent(id)}`),
  unlock: (id: string) => api.post<{ ok: boolean }>(`/api/agent-tokens/${encodeURIComponent(id)}/unlock`),
};

/** The file the `kagent` command and `kagentd mcp` read the token from, unless told otherwise. */
export const TOKEN_FILE = "~/.config/kagent-agent/token";
