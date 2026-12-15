// The router as `GET /api/net` and `PUT /api/net/router` give it (api.md section 5). The password is never part of an answer.
import { api } from "../../api";

export interface RouterCfg {
  host: string;
  user: string;
  fingerprint: string;
  flowPort: number;
  honeypotIp: string;
  trapUser: string;
  https: boolean;
}

export interface RouterLive {
  ok: boolean;
  error?: string;
  resource?: Record<string, unknown>;
}

export interface NetState {
  configured: boolean;
  config: RouterCfg;
  router: RouterLive;
}

export const EMPTY_CFG: RouterCfg = { host: "", user: "kagent-ro", fingerprint: "", flowPort: 2055, honeypotIp: "", trapUser: "", https: true };

export const readRouter = () => api.get<NetState>("/api/net");

/** Saves the form. `password` is sent only when the owner typed one; the answer has none. */
export const saveRouter = (cfg: RouterCfg, password: string) => {
  const body: Record<string, unknown> = { ...cfg };
  if (password) body.password = password;
  return api.put<{ config: RouterCfg; router: RouterLive }>("/api/net/router", body);
};
