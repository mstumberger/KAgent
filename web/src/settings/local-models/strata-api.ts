// The controls of Strata (local-models.md section 13H.2): its saved services, and a model file on the disk added as a new one.
import { api } from "../../api";

export interface StrataService {
  id: string;
  name: string;
  model: string;
  context: number | null;
  port: number | null;
  /** Model files its config names that are gone: it cannot start. */
  missing: string[];
  /** Strata's own word: `stopped`, `starting`, `ready`, `failed`, `stale`. */
  state: string;
  url: string | null;
}

export interface StrataView {
  services: StrataService[];
  op: { what: string; service: string; running: boolean; error: string | null } | null;
}

export interface NewService {
  path: string;
  name: string;
  context: number;
}

export interface ServicePlan {
  service: string;
  title: string;
  port: number;
  downloadGb: number;
  text: string;
}

const at = (what: string) => `/api/local-models/strata/${what}`;

export const strataApi = {
  view: () => api.get<StrataView>("/api/local-models/strata"),
  start: (service: string) => api.post<void>(at("start"), { service }),
  stop: (service: string) => api.post<void>(at("stop"), { service }),
  restart: (service: string) => api.post<void>(at("restart"), { service }),
  free: (service: string) => api.post<void>(at("free"), { service }),
  plan: (body: NewService) => api.post<ServicePlan>(at("plan"), body),
  add: (body: NewService, downloadGb: number) => api.post<void>(at("add"), { ...body, downloadGb }),
};
