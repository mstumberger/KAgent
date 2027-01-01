// The tool groups as the settings pages show them (tools.md): the id on the chip, what the
// group holds as its tooltip. `agent` is the only group whose name does not say what it
// holds, so its chip carries a short label too.

const ABOUT: Record<string, string> = {
  system: "System facts: CPU, memory, disks, processes, logs",
  kernel: "Kernel: modules, parameters, messages",
  services: "Services and units",
  hardware: "Hardware: devices, sensors, power",
  skills: "Skills: load and save playbooks",
  tasks: "Scheduled tasks and reminders",
  agent: "The agent's own work: the todo list, plan mode and subagents",
  memory: "Memory: remember and recall",
  files: "Files: read, search, write",
  web: "Web: fetch and search",
  calendar: "Google Calendar: events, places and the morning report",
  home: "Home Assistant: the devices of your home, when it is switched on",
  kube: "Kubernetes: reads the clusters you listed, when it is switched on",
  security: "Security: intrusion checks",
  change: "Changes: packages, undo",
  desktop: "Desktop: apps, windows, media, browser, typing",
  shell: "Shell commands",
  trace: "eBPF tracing",
  router: "The router (MikroTik)",
  other: "Tools outside the groups",
};

/** The text of a group's chip. */
export function groupLabel(group: string): string {
  return group === "agent" ? "agent: todo, plan, subagents" : group;
}

/** The tooltip of a group's chip. */
export function groupAbout(group: string): string | undefined {
  return ABOUT[group];
}

// The names of the groups where the context card lists them (context.md section 3).
const NAMES: Record<string, string> = {
  system: "System facts",
  kernel: "Kernel",
  services: "Services",
  hardware: "Hardware",
  skills: "Skills",
  tasks: "Scheduled tasks",
  agent: "Agent: todo, plan, subagents",
  memory: "Memory",
  files: "Files",
  web: "Web",
  media: "Pictures and speech",
  calendar: "Google Calendar",
  home: "Home Assistant",
  kube: "Kubernetes",
  security: "Security",
  seccheck: "Security checks",
  change: "Changes: packages, undo",
  desktop: "Desktop",
  shell: "Shell commands",
  trace: "eBPF tracing",
  router: "Router",
  network: "Network guard",
  coders: "Coding agents",
  other: "Other tools",
};

/** The display name of a group, the server of an MCP group; `fallback` for a group that is not in the table. */
export function groupName(group: string, fallback: string = group): string {
  return group.startsWith("mcp__") ? `MCP: ${group.slice(5)}` : (NAMES[group] ?? fallback);
}
