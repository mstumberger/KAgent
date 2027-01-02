// The mailbox watches as the owner's routes give and take them (mail-watch.md sections 2 and 10, api.md section 38).
export interface Sender {
  address: string;
  tools: string[];
}

/** The whole form of `POST` and `PUT /api/mail-watches`; the daemon refuses an unknown field. */
export interface WatchForm {
  enabled: boolean;
  name: string;
  account: { host: string; port: number; user: string; mailbox: string; pollSeconds: number };
  senders: Sender[];
  auth: { server: string };
  what: string;
  model: string | null;
  deliver: ("desktop" | "session" | "telegram")[];
  maxBytes: number;
  policy: { cooldownSec: number; maxPerDay: number };
}

export interface Receipt {
  hash: string;
  at: string;
  state: "claimed" | "read" | "failed";
  reason?: string | null;
  session?: string | null;
  /** It is being read right now, by the watch or by Read now (section 6 rule 5): not stored. */
  reading?: boolean;
}

export interface WatchView extends WatchForm {
  id: string;
  /** What the owner saw of the watch: the switch names it (section 2 rule 11). */
  revision: string;
  problem: string | null;
  hasPassword: boolean;
  checked: boolean;
  passwordRefused: boolean;
  mismatch: boolean;
  receipts: Receipt[];
}

export interface Decision {
  at: string;
  slot?: string;
  decision: string;
  reason?: string | null;
  count?: number | null;
}

export interface Checked {
  passed: boolean;
  connected: boolean;
  reason?: string;
  idle: boolean;
  headers: number;
  dmarc?: string;
}

/** The six tools a sender can be given (section 7, a fixed table of the daemon) and what each lets a message of that sender do. */
export const TOOLS: { name: string; says: string; writes: boolean }[] = [
  { name: "ticket_add", says: "Add a ticket to the Inbox. It never starts work by itself.", writes: true },
  { name: "reminder_add", says: "Add one reminder on the desktop, once.", writes: true },
  { name: "memory_propose", says: "Propose a memory. It is held until you accept it.", writes: true },
  { name: "calendar_read", says: "Read your calendar's events of up to 31 days.", writes: false },
  { name: "tickets_read", says: "Read your tickets: a list of up to 20, or one.", writes: false },
  { name: "memory_read", says: "Read your memories: a search of up to 5, or one.", writes: false },
];

/** Where an answer can go besides the watch's conversation, which always keeps it (section 2 rule 6). */
export const CHANNELS: { name: "desktop" | "telegram"; says: string }[] = [
  { name: "desktop", says: "A notification on the desktop with the first 200 characters." },
  { name: "telegram", says: "The whole answer to your paired Telegram chat. Nothing while the bot is off." },
];

export const emptyForm = (): WatchForm => ({
  enabled: false,
  name: "",
  account: { host: "", port: 993, user: "", mailbox: "INBOX", pollSeconds: 300 },
  senders: [{ address: "", tools: [] }],
  auth: { server: "" },
  what: "Say who wants what and by when. Reply NOTHING for a newsletter.",
  model: null,
  deliver: ["desktop", "session"],
  maxBytes: 20000,
  policy: { cooldownSec: 0, maxPerDay: 20 },
});

/** The form of a watch: its view without what only the daemon writes. */
export function formOf(w: WatchView): WatchForm {
  return { enabled: w.enabled, name: w.name, account: { ...w.account }, senders: w.senders.map((s) => ({ address: s.address, tools: [...s.tools] })), auth: { ...w.auth }, what: w.what, model: w.model, deliver: [...w.deliver], maxBytes: w.maxBytes, policy: { ...w.policy } };
}

/** Why the watch cannot be switched on yet (section 2 rule 2), or "" when it can. */
export function notReady(w: WatchView): string {
  if (w.problem) return "It does not carry KAgent's signature: open it, look at every field and save it first.";
  if (!w.hasPassword) return "It has no password yet.";
  if (!w.model) return "It has no model yet.";
  if (w.senders.length === 0) return "It has no sender yet.";
  if (!w.checked) return "Press Check first: it must pass for this account and this server name.";
  return "";
}
