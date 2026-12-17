// The confirm sheets of the lockdown and the DNS sessions (network-guard.md sections 22.5 and 23.1): what happens, what it costs or stops,
// what keeps working, until when, and how to end it, in plain words.
import { clock, hours, type Act, type Plan, type Words } from "./actions";

type GuardAct = Extract<Act, { kind: "lockdown" | "dnsWatch" | "dnsSwitch" }>;

const FASTTRACK = "While it runs, the router turns FastTrack off for the whole house, so forwarded traffic takes more of the router's CPU. That is why a session is short and ends by itself.";

export function guardWords(a: GuardAct, plan: Plan | null): Words {
  switch (a.kind) {
    case "lockdown": {
      const until = plan ? clock(plan.until) : `${hours(a.minutes)} from now`;
      // The dry run says whether the router has the IPv6 rule; without it only IPv4 is cut, and the sheet says so plainly.
      const noV6 = plan?.ipv6 === false;
      const stops = "websites, streaming, video calls, games, apps on phones on the Wi-Fi, smart speakers, cloud cameras and updates. KAgent's own cloud models and the Telegram bot stop too: only a local model keeps answering.";
      return {
        title: `Lock down the house for ${hours(a.minutes)}`,
        lines: [
          noV6
            ? { label: "What stops", text: `Every device in your house loses the internet over IPv4: ${stops} IPv6 traffic is NOT cut: your router has no lockdown rule for IPv6, so a device that reaches the internet over IPv6 keeps it.` }
            : { label: "What stops", text: `Every device in your house loses the internet, over IPv4 and IPv6: ${stops}` },
          { label: "What keeps working", text: "The network inside your house: devices still reach each other, printers and a NAS. The router and its settings. KAgent's window on this PC." },
          { label: "Until when", text: `The router ends it by itself: ${until}, also if KAgent stops. A restart of the router ends it too.` },
          { label: "How to end it sooner", text: "Press End now on the Lockdown card: that removes exactly KAgent's lockdown entries (IPv4 and IPv6) and nothing else." },
        ],
        warn: noV6
          ? "IPv6 is not cut: paste the IPv6 lockdown line of the setup (kagentd mikrotik-setup) on the router to cut it too. Not verified on your router: connections it already fast-tracks may keep going."
          : "Not verified on your router: connections it already fast-tracks may keep going. Test it once when nothing is at stake.",
        confirm: `Lock down for ${hours(a.minutes)}`,
        danger: true,
      };
    }
    case "dnsWatch": {
      const who = a.name ? `${a.name} (${a.device})` : a.device;
      const until = plan ? clock(plan.until) : `${hours(a.minutes)} from now`;
      return {
        title: `Watch the DNS of ${a.name || a.device} for ${hours(a.minutes)}`,
        lines: [
          { label: "What happens", text: `KAgent asks your router to copy the DNS questions of ${who} to this PC and keeps only the names it asks for. Nothing else of its traffic is kept.` },
          { label: "What it costs", text: FASTTRACK },
          { label: "What it cannot see", text: "DNS over HTTPS or TLS (browsers with secure DNS, many phones), traffic the router's switch chip forwards by itself, and names the device already knows." },
          { label: "Until when", text: `It ends by itself: ${until}. The names stay on this PC only, 24 hours by default.` },
          { label: "How to stop", text: "Press Stop on the DNS card. Your own sniffer settings on the router are written back at the end, with the stream always off: if you streamed elsewhere before, switch it on again yourself." },
          { label: "If KAgent stops", text: "KAgent stops the sniffer when it quits. If KAgent dies and does not come back, the sniffer keeps running until KAgent starts again and stops it: the router has no time limit KAgent can set." },
        ],
        confirm: `Watch for ${hours(a.minutes)}`,
        danger: false,
      };
    }
    case "dnsSwitch":
      return a.enabled
        ? {
            title: "Allow DNS sessions of the router's sniffer",
            lines: [
              { label: "What happens", text: "You can then see which names one device asks for, a few minutes at a time. A session starts only when you press Watch on the DNS card, never by itself, and no tool or agent can start one." },
              { label: "What it costs", text: FASTTRACK },
              { label: "The router", text: "The router user kagent-rw needs the sniff policy: the line is in the setup lines (kagentd mikrotik-setup). KAgent never pastes it." },
              { label: "How to undo", text: "Switch it off here: no new session can start." },
            ],
            confirm: "Allow DNS sessions",
            danger: false,
          }
        : {
            title: "Stop DNS sessions",
            lines: [
              { label: "What happens", text: "No new DNS session can start. The names already kept stay until they expire." },
              { label: "How to undo", text: "Allow it again here." },
            ],
            confirm: "Switch off",
            danger: false,
          };
  }
}
