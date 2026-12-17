// The owner's actions of the Network view (network-guard.md section 21): what each button asks the daemon, and the plain words of the
// confirm sheet. Every name and address in these sentences is text: a host name is the attacker's data and is never markup.
import { api } from "../../api";
import { saveSettings } from "../../settings/useSettingPatch";
import { guardWords } from "./guardWords";

export type ListKey = "trusted" | "never_block" | "never_quarantine";

/** What the owner pressed. The ones with a sheet ask first; `undo` and `ignore` are one click. */
export type Act =
  | { kind: "block"; target: string; minutes: number; alertId?: string; who?: string }
  | { kind: "quarantine"; device: string; name: string; minutes: number; alertId?: string }
  | { kind: "trust"; value: string; alertId?: string; who?: string }
  | { kind: "listAdd"; list: ListKey; value: string; note: string }
  | { kind: "listRemove"; list: ListKey; value: string }
  | { kind: "switch"; enabled: boolean }
  | { kind: "lockdown"; minutes: number }
  | { kind: "dnsWatch"; device: string; name: string; minutes: number }
  | { kind: "dnsSwitch"; enabled: boolean };

/** A dry run's answer: the block and quarantine carry the target and the containment check, the lockdown and the DNS session the minutes. */
export interface Plan {
  ok: true;
  target?: string;
  timeout?: string;
  until: number;
  comment?: string;
  containment?: boolean | null;
  minutes?: number;
  /** A lockdown: whether its IPv6 half will be cut too (the owner's IPv6 rule is there). */
  ipv6?: boolean;
}

export interface Targets {
  device: string | null;
  remote: string | null;
  deviceName: string | null;
  rule: string;
}

export const LIST_NAMES: Record<ListKey, string> = { trusted: "Trusted", never_block: "Never block", never_quarantine: "Never quarantine" };

export const hours = (m: number) => (m % 1440 === 0 ? `${m / 1440} day${m === 1440 ? "" : "s"}` : m % 60 === 0 ? `${m / 60} hour${m === 60 ? "" : "s"}` : `${m} minutes`);
export const clock = (t: number) => new Date(t * 1000).toLocaleString([], { weekday: "short", hour: "2-digit", minute: "2-digit" });

/** Does the act need the daemon's checks first (a dry run)? */
export const needsPlan = (a: Act) => a.kind === "block" || a.kind === "quarantine" || a.kind === "lockdown" || a.kind === "dnsWatch";

export const send = {
  plan: (a: Act) =>
    a.kind === "block"
      ? api.post<Plan>("/api/netguard/blocks", { target: a.target, minutes: a.minutes, alertId: a.alertId, dryRun: true })
      : a.kind === "quarantine"
        ? api.post<Plan>("/api/netguard/quarantine", { device: a.device, minutes: a.minutes, alertId: a.alertId, dryRun: true })
        : a.kind === "lockdown"
          ? api.post<Plan>("/api/netguard/lockdown", { minutes: a.minutes, dryRun: true })
          : a.kind === "dnsWatch"
            ? api.post<Plan>("/api/netguard/dns/session", { device: a.device, minutes: a.minutes, dryRun: true })
            : Promise.reject(new Error("no plan")),
  run: async (a: Act): Promise<string> => {
    switch (a.kind) {
      case "block": {
        const r = await api.post<{ until: number }>("/api/netguard/blocks", { target: a.target, minutes: a.minutes, alertId: a.alertId, reason: a.who ? `${a.who}` : "blocked from the Network view" });
        if (a.alertId) await ack(a.alertId, "blocked from the Network view");
        return `Blocked ${a.target} until ${clock(r.until)}.`;
      }
      case "quarantine": {
        const r = await api.post<{ until: number }>("/api/netguard/quarantine", { device: a.device, minutes: a.minutes, alertId: a.alertId });
        if (a.alertId) await ack(a.alertId, "quarantined from the Network view");
        return `Quarantined ${a.name || a.device} until ${clock(r.until)}.`;
      }
      case "trust":
        await api.post(`/api/netguard/lists/trusted`, { value: a.value, note: "trusted from the Network view" });
        if (a.alertId) await ack(a.alertId, "trusted from the Network view");
        return `${a.value} is trusted: no alert will be raised for it.`;
      case "listAdd":
        await api.post(`/api/netguard/lists/${a.list}`, { value: a.value, note: a.note });
        return `${a.value} added to ${LIST_NAMES[a.list]}.`;
      case "listRemove":
        await api.del(`/api/netguard/lists/${a.list}?value=${encodeURIComponent(a.value)}`);
        return `${a.value} removed from ${LIST_NAMES[a.list]}.`;
      case "switch":
        await saveSettings("netguard", { blocking: { enabled: a.enabled } });
        return a.enabled ? "Blocking is on." : "Blocking is off.";
      case "lockdown": {
        const r = await api.post<{ until: number }>("/api/netguard/lockdown", { minutes: a.minutes });
        return `The house is off the internet until ${clock(r.until)}. The router ends it by itself; End now ends it sooner.`;
      }
      case "dnsWatch": {
        const r = await api.post<{ until: number }>("/api/netguard/dns/session", { device: a.device, minutes: a.minutes });
        return `Watching the DNS of ${a.name || a.device} until ${clock(r.until)}.`;
      }
      case "dnsSwitch":
        await saveSettings("netguard", { dns: { enabled: a.enabled } });
        return a.enabled ? "DNS sessions are allowed: pick a device and press Watch." : "DNS sessions are off.";
    }
  },
  undo: (id: string) => api.del<{ removed: number; text: string }>(`/api/netguard/blocks/${encodeURIComponent(id)}`),
  name: (mac: string, name: string) => api.put<{ name: string }>(`/api/netguard/devices/${encodeURIComponent(mac)}/name`, { name }),
  pause: (minutes: number) => (minutes > 0 ? api.post("/api/netguard/pause", { minutes }) : api.del("/api/netguard/pause")),
  targets: (id: string) => api.get<Targets>(`/api/netguard/alerts/${encodeURIComponent(id)}/targets`),
};

/** Ignore: the alert is acknowledged and nothing else changes. */
export const ack = (id: string, note: string) => api.post(`/api/alerts/${encodeURIComponent(id)}/ack`, { note });

export interface Words {
  title: string;
  /** Plain sentences, in the order: what happens, to whom, until when, how to undo. */
  lines: { label: string; text: string }[];
  warn?: string;
  confirm: string;
  danger: boolean;
}

/** The sheet's words. `plan` is the daemon's dry run, when the act has one. */
export function words(a: Act, plan: Plan | null, caps?: { entries: number; perMinute: number; perHour: number }): Words {
  switch (a.kind) {
    case "lockdown":
    case "dnsWatch":
    case "dnsSwitch":
      return guardWords(a, plan);
    case "block": {
      const until = plan ? clock(plan.until) : `${hours(a.minutes)} from now`;
      return {
        title: `Block ${a.target} for ${hours(a.minutes)}`,
        lines: [
          { label: "What happens", text: `KAgent asks your router to drop all traffic to and from ${a.target}. Anything in your house that talks to it stops reaching it.` },
          { label: "To whom", text: `${a.target}${a.who ? ` (${a.who})` : ""}, an address on the internet.` },
          { label: "Until when", text: `The router ends it by itself: ${until}.` },
          { label: "How to undo", text: "Press Undo on the Blocks card: that removes exactly this entry and nothing else." },
        ],
        warn: plan && plan.containment === false ? "The router has no drop rule for KAgent's block list yet, so this will not cut anything until you paste the lines of kagentd mikrotik-setup." : undefined,
        confirm: `Block for ${hours(a.minutes)}`,
        danger: true,
      };
    }
    case "quarantine": {
      const who = a.name ? `${a.name} (${a.device})` : a.device;
      const until = plan ? clock(plan.until) : `${hours(a.minutes)} from now`;
      return {
        title: `Quarantine ${a.name || a.device} for ${hours(a.minutes)}`,
        lines: [
          { label: "What happens", text: `KAgent asks your router to cut this device off from the internet and from the rest of your network. It can still reach the router itself.` },
          { label: "To whom", text: `${who}, a device on your home network.` },
          { label: "Until when", text: `The router ends it by itself: ${until}.` },
          { label: "How to undo", text: "Press Release on the Blocks card: that removes exactly this entry and nothing else." },
        ],
        warn: plan && plan.containment === false ? "The router has no drop rule for KAgent's quarantine list yet, so this will not cut anything until you paste the lines of kagentd mikrotik-setup." : undefined,
        confirm: `Quarantine for ${hours(a.minutes)}`,
        danger: true,
      };
    }
    case "trust":
      return {
        title: `Trust ${a.value}`,
        lines: [
          { label: "What happens", text: `KAgent stops raising alerts for ${a.value}. It stays on the Trusted list until you remove it.` },
          { label: "To whom", text: `${a.value}${a.who ? ` (${a.who})` : ""}.` },
          { label: "Until when", text: "Until you remove it from the list." },
          { label: "How to undo", text: "Remove it from the Trusted list on the Lists card." },
        ],
        warn: "If it is blocked right now, KAgent asks you to unblock it first.",
        confirm: "Trust",
        danger: false,
      };
    case "listAdd":
      return {
        title: `Add ${a.value} to ${LIST_NAMES[a.list]}`,
        lines: [
          { label: "What happens", text: a.list === "trusted" ? "KAgent raises no alert for it." : a.list === "never_block" ? "KAgent will never block it." : "KAgent will never quarantine it." },
          { label: "To whom", text: a.value },
          { label: "Until when", text: "Until you remove it from the list." },
          { label: "How to undo", text: `Remove it from the ${LIST_NAMES[a.list]} list on the Lists card.` },
        ],
        confirm: "Add",
        danger: false,
      };
    case "listRemove":
      return {
        title: `Remove ${a.value} from ${LIST_NAMES[a.list]}`,
        lines: [
          { label: "What happens", text: `${a.value} no longer has this protection.` },
          { label: "To whom", text: a.value },
          { label: "Until when", text: "From now on." },
          { label: "How to undo", text: `Add it again to the ${LIST_NAMES[a.list]} list.` },
        ],
        confirm: "Remove",
        danger: false,
      };
    case "switch":
      return a.enabled
        ? {
            title: "Allow KAgent to block at the router",
            lines: [
              { label: "What happens", text: "KAgent may write into three lists on your router, kagent-block, kagent-quarantine and kagent-lockdown, and nowhere else. It does so only when you press a button or approve a card. It never blocks by itself." },
              { label: "Limits", text: caps ? `Caps: ${caps.entries} entries at a time, ${caps.perMinute} a minute, ${caps.perHour} an hour.` : "The caps are in Settings." },
              { label: "Until when", text: "Every block has an expiry the router enforces. Nothing is permanent." },
              { label: "How to undo", text: "Switch it off here: new blocks are refused at once. Existing blocks end by themselves or with Undo." },
            ],
            warn: "A block only cuts traffic when you have pasted the drop rules on the router. Run kagentd mikrotik-setup, read the lines, and paste them yourself. KAgent never pastes them.",
            confirm: "Allow blocking",
            danger: true,
          }
        : {
            title: "Stop KAgent from blocking",
            lines: [
              { label: "What happens", text: "Every new block and quarantine is refused before anything is sent to the router." },
              { label: "To whom", text: "KAgent, its tools and the buttons of this view." },
              { label: "Until when", text: "Until you allow blocking again." },
              { label: "How to undo", text: "Allow it again here. Unblock and release always work." },
            ],
            confirm: "Switch off",
            danger: false,
          };
  }
}
