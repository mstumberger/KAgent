// The capture key lives here and nowhere else: extension storage, read by the worker only. It is never sent to a content script or a
// page, and never put in a message (a panel asks the worker to call the daemon; it does not call it).

import { DEFAULTS, type Defaults } from "../shared/types.ts";
import { ext, selfId } from "../shared/ext.ts";

interface Paired {
  key: string;
  extensionId: string;
  pairedAt: string;
}

export async function getKey(): Promise<Paired | null> {
  const got = await ext.storage.local.get("paired");
  const p = got["paired"] as Paired | undefined;
  return p && typeof p.key === "string" && p.key.startsWith("kc_") ? p : null;
}

export async function setKey(key: string): Promise<void> {
  const paired: Paired = { key, extensionId: selfId(), pairedAt: new Date().toISOString() };
  await ext.storage.local.set({ paired });
}

export async function clearKey(): Promise<void> {
  await ext.storage.local.remove("paired");
}

export async function getDefaults(): Promise<Defaults> {
  const got = await ext.storage.local.get("defaults");
  return { ...DEFAULTS, ...((got["defaults"] as Partial<Defaults> | undefined) ?? {}) };
}

export async function setDefaults(d: Defaults): Promise<void> {
  await ext.storage.local.set({ defaults: d });
}
