// The settings pages (ui-settings.md section 3): the menu, the deep-link check and the
// render switch all come from this list. A new page is one file under sections/ plus
// one entry here, and its id in `ui.rs` SECTIONS. The order here is the order of the menu (tree.ts).
import type { ComponentType } from "react";
import { nameSections } from "../router/route";
import General from "./sections/General";
import RootAccess from "./sections/RootAccess";
import WindowHost from "./sections/WindowHost";
import ScreenWatch from "./sections/ScreenWatch";
import Footprint from "./sections/Footprint";
import Appearance from "./sections/Appearance";
import ProvidersSection from "./sections/models/ProvidersSection";
import ModelSettingsSection from "./sections/models/ModelSettingsSection";
import RoutesSection from "./sections/models/RoutesSection";
import MediaSection from "./sections/models/MediaSection";
import VoiceSection from "./sections/Voice";
import VoiceAudio from "./sections/VoiceAudio";
import Speech from "./sections/Speech";
import VoiceThinking from "./sections/VoiceThinking";
import BrowserSection from "./sections/Browser";
import Desktop from "./sections/Desktop";
import ProjectRules from "./sections/ProjectRules";
import Projects from "./sections/Projects";
import Watchers from "./sections/Watchers";
import NetworkSection from "./sections/Network";
import SecurityChecks from "./sections/SecurityChecks";
import TimeTracker from "./sections/TimeTracker";
import TrackerHours from "./sections/TrackerHours";
import TrackerBreaks from "./sections/TrackerBreaks";
import TrackerEvidence from "./sections/TrackerEvidence";
import TrackerJira from "./sections/TrackerJira";
import MarketsSection from "./sections/Markets";
import MarketFeeds from "./sections/MarketFeeds";
import MarketAlerts from "./sections/MarketAlerts";
import WebSection from "./sections/Web";
import Skills from "./sections/Skills";
import Memory from "./sections/Memory";
import Tools from "./sections/Tools";
import ToolGroups from "./sections/ToolGroups";
import ToolList from "./sections/ToolList";
import TurnLimits from "./sections/TurnLimits";
import Subagents from "./sections/Subagents";
import Coders from "./sections/Coders";
import CoderLimits from "./sections/CoderLimits";
import TicketPlans from "./sections/TicketPlans";
import CoderReview from "./sections/CoderReview";
import Workflows from "./sections/Workflows";
import WorkflowSandbox from "./sections/WorkflowSandbox";
import WorkflowPublish from "./sections/WorkflowPublish";
import WorkflowScorecard from "./sections/WorkflowScorecard";
import Hooks from "./sections/Hooks";
import TasksSection from "./sections/Tasks";
import Telegram from "./sections/Telegram";
import TelegramNotices from "./sections/TelegramNotices";
import TelegramVoice from "./sections/TelegramVoice";
import HomeAssistant from "./sections/HomeAssistant";
import AgentSecrets from "./sections/AgentSecrets";
import MailWatches from "./sections/MailWatches";
import CalendarSection from "./sections/Calendar";
import CalendarPlaces from "./sections/CalendarPlaces";
import MorningReport from "./sections/MorningReport";
import LocalModels from "./sections/LocalModels";
import LlamaCpp from "./sections/LlamaCpp";
import Strata from "./sections/Strata";
import Ollama from "./sections/Ollama";
import Ocr from "./sections/Ocr";
import ModelDownloads from "./sections/ModelDownloads";
import Mcp from "./sections/Mcp";
import ImportGuide from "./sections/Import";
import UsageSection from "./sections/Usage";
import OutsideAgents from "./sections/OutsideAgents";
import Training from "./sections/Training";
import RemoteAccess from "./sections/RemoteAccess";
import RemoteDevices from "./sections/RemoteDevices";
import About from "./sections/About";
import WhatsNew from "./sections/WhatsNew";

export type SectionGroup = "General" | "Models and voice" | "Agent" | "Work" | "Watching" | "Connections";

/** What the shell passes to a page: the title and description of its entry. */
export interface SectionProps {
  title: string;
  description: string;
}

export interface Section {
  id: string;
  title: string;
  group: SectionGroup;
  /** The parent this page is a sub-page of (tree.ts `PARENTS`); the address stays flat. */
  parent?: string;
  /** One line under the title of the page. */
  description: string;
  /** Other names of the page, shown as the tooltip of its menu item. */
  keywords: string[];
  /** Icon of the menu item (components/Icon.tsx). */
  icon: string;
  component: ComponentType<SectionProps>;
}

export const SECTIONS: Section[] = [
  {
    id: "general",
    title: "General",
    group: "General",
    parent: "general",
    description: "Who KAgent is to you and how it starts.",
    keywords: ["persona", "name", "language", "startup", "greeting", "widget"],
    icon: "sliders",
    component: General,
  },
  {
    id: "root",
    title: "Root access",
    group: "General",
    parent: "general",
    description: "The root helper, and what may run as root.",
    keywords: ["root helper", "privilege", "sudo", "pkexec", "root shell", "system update", "upgrade"],
    icon: "shield",
    component: RootAccess,
  },
  {
    id: "appearance",
    title: "Appearance",
    group: "General",
    description: "The colours and the type: System Interface or KAgent, dark, light, or as the system is set.",
    keywords: ["theme", "dark", "light", "auto", "system", "colours", "skin", "System Interface", "brand", "Nunito"],
    icon: "contrast",
    component: Appearance,
  },
  {
    id: "desktop",
    title: "Desktop and apps",
    group: "General",
    parent: "desktop",
    description: "The editor that opens your code, and the folders that hold your projects.",
    keywords: ["editor", "VS Code", "projects", "folders", "apps"],
    icon: "monitor",
    component: Desktop,
  },
  {
    id: "window",
    title: "Window",
    group: "General",
    parent: "desktop",
    description: "The program that shows KAgent's own window.",
    keywords: ["window", "Brave", "Tauri", "widget"],
    icon: "monitor",
    component: WindowHost,
  },
  {
    id: "screen-watch",
    title: "Screen watch",
    group: "General",
    parent: "desktop",
    description: "Whether KAgent may watch your screen when asked, and which local model looks.",
    keywords: ["screen", "watch", "vision", "monitor", "cloud", "telegram"],
    icon: "monitor",
    component: ScreenWatch,
  },
  {
    id: "footprint",
    title: "Storage and power",
    group: "General",
    parent: "desktop",
    description: "What KAgent keeps on this machine and how its own window behaves when hidden. The defaults suit most machines.",
    keywords: ["footprint", "memory", "logs", "cache", "clean up", "screenshots", "battery", "hidden window", "keep alive", "audit"],
    icon: "box",
    component: Footprint,
  },
  {
    id: "about",
    title: "About",
    group: "General",
    parent: "about",
    description: "The KAgent brand: the System Interface mark and wordmark.",
    keywords: ["about", "brand", "mark", "logo", "System Interface", "KAgent", "version"],
    icon: "box",
    component: About,
  },
  {
    id: "whats-new",
    title: "What's new",
    group: "General",
    parent: "about",
    description: "What changed in this version of KAgent, with the steps to try it.",
    keywords: ["what is new", "what's new", "release", "version", "changes", "new features", "kaj je novega"],
    icon: "list",
    component: WhatsNew,
  },
  {
    id: "models",
    title: "Providers",
    group: "Models and voice",
    parent: "models",
    description: "The providers and their models. Keys stay in your desktop keyring.",
    keywords: ["provider", "API key", "credential", "connection", "base URL", "test", "usage", "limits", "tokens", "Gemini", "Ollama"],
    icon: "box",
    component: ProvidersSection,
  },
  {
    id: "model-settings",
    title: "Model settings",
    group: "Models and voice",
    parent: "models",
    description: "Which model does which job, and the temperature.",
    keywords: ["default", "chat model", "fallback", "fast", "vision", "temperature", "decision model", "image model", "video model", "music model"],
    icon: "sliders",
    component: ModelSettingsSection,
  },
  {
    id: "model-routes",
    title: "Routes",
    group: "Models and voice",
    parent: "models",
    description: "Ordered lists of models for a job: when one cannot answer, the next takes over.",
    keywords: ["route", "rotation", "reliability", "order", "fallback", "limit", "key"],
    icon: "list",
    component: RoutesSection,
  },
  {
    id: "model-media",
    title: "Media and recipes",
    group: "Models and voice",
    parent: "models",
    description: "What pictures and speech may cost, and saved ways to make them.",
    keywords: ["media", "budget", "cost", "price", "speech prices", "recipe", "picture", "image"],
    icon: "image",
    component: MediaSection,
  },
  {
    id: "local-models",
    title: "Local models",
    group: "Models and voice",
    parent: "models",
    description: "What is on this machine: its graphics cards and memory, the installed models and their folder.",
    keywords: ["gpu", "vram", "RAM", "library", "llama.cpp", "load", "unload", "speed", "models folder", "move", "gguf", "offline", "local", "offload"],
    icon: "bot",
    component: LocalModels,
  },
  {
    id: "llama-cpp",
    title: "llama.cpp",
    group: "Models and voice",
    parent: "models",
    description: "The runtime KAgent drives itself: its state, setting it up, and your own server.",
    keywords: ["llama.cpp", "llama-server", "router", "build", "update", "CUDA", "Vulkan", "runtime", "gguf"],
    icon: "terminal",
    component: LlamaCpp,
  },
  {
    id: "strata",
    title: "Strata",
    group: "Models and voice",
    parent: "models",
    description: "Your own Strata: its server, its saved services and their memory, and a downloaded model added.",
    keywords: ["strata", "MoE", "offload", "RAM", "server", "large model", "CUDA", "local"],
    icon: "terminal",
    component: Strata,
  },
  {
    id: "ollama",
    title: "Ollama",
    group: "Models and voice",
    parent: "models",
    description: "Whether Ollama runs, its models, and moving them to llama.cpp.",
    keywords: ["ollama", "serve", "systemctl", "installed", "migrate", "move", "remove", "vision", "fallback"],
    icon: "box",
    component: Ollama,
  },
  {
    id: "model-downloads",
    title: "Download models",
    group: "Models and voice",
    parent: "models",
    description: "Recommended models, a search of Hugging Face and your list. Nothing downloads until you press.",
    keywords: ["download", "recommended", "install", "Hugging Face", "token", "gemma", "qwen", "llama", "vision", "embedding", "gguf", "my list", "progress"],
    icon: "download",
    component: ModelDownloads,
  },
  {
    id: "ocr",
    title: "Text from images",
    group: "Models and voice",
    parent: "models",
    description: "Read the text of pictures and documents on this machine.",
    keywords: ["OCR", "OCRia", "Tesseract", "scan", "PDF", "screenshot", "read text", "Slovenian", "licence"],
    icon: "image",
    component: Ocr,
  },
  {
    id: "voice",
    title: "Voice",
    group: "Models and voice",
    parent: "voice",
    description: "The live model, the voice, the look of the orb and what starts by itself.",
    keywords: ["live model", "Gemini live", "orb", "pause media", "volume", "listen on start", "greeting"],
    icon: "mic",
    component: VoiceSection,
  },
  {
    id: "voice-audio",
    title: "Audio",
    group: "Models and voice",
    parent: "voice",
    description: "Where the microphone and the speaker of a voice session are.",
    keywords: ["audio", "microphone", "speaker", "echo cancellation", "PipeWire"],
    icon: "mic",
    component: VoiceAudio,
  },
  {
    id: "speech",
    title: "Speech",
    group: "Models and voice",
    parent: "voice",
    description: "Speech to text and text to speech: the providers, their keys and the voice engine.",
    keywords: ["speech to text", "text to speech", "pipeline", "engine", "whisper", "Piper", "ElevenLabs", "API key"],
    icon: "mic",
    component: Speech,
  },
  {
    id: "voice-thinking",
    title: "Thinking",
    group: "Models and voice",
    parent: "voice",
    description: "Who understands what you say and acts on it.",
    keywords: ["thinking", "brain", "tools", "context", "vocabulary", "chat model"],
    icon: "mic",
    component: VoiceThinking,
  },
  {
    id: "usage",
    title: "Usage",
    group: "Models and voice",
    description: "What your models were asked for, by provider and model and by who used it, the limits now, and the table as CSV or JSON.",
    keywords: ["usage", "tokens", "requests", "cost", "limits", "quota", "report", "export", "csv", "reserve"],
    icon: "list",
    component: UsageSection,
  },
  {
    id: "training",
    title: "Training",
    group: "Models and voice",
    description: "Teach a local model a skill: a teacher writes tasks, only those that compile and pass are kept, and the model is offered only if it beats its base.",
    keywords: ["distill", "fine-tune", "teacher", "student", "QLoRA", "adapter", "synthetic data", "Rust", "sandbox", "held-out", "night"],
    icon: "bot",
    component: Training,
  },
  {
    id: "skills",
    title: "Skills",
    group: "Agent",
    description: "What KAgent knows how to do: the playbooks it ships with and the skills you or the agent write.",
    keywords: ["skills", "playbooks", "SKILL.md", "slash", "load_skill", "skill_save"],
    icon: "book",
    component: Skills,
  },
  {
    id: "memory",
    title: "Memory",
    group: "Agent",
    description: "What KAgent remembers about you and this machine from one session to the next.",
    keywords: ["memory", "remember", "recall", "facts", "preferences", "MEMORY.md", "memory_save"],
    icon: "talk",
    component: Memory,
  },
  {
    id: "tools",
    title: "Permissions",
    group: "Agent",
    parent: "tools",
    description: "What the agent may do without asking: the permission mode, allowed commands and always-allow rules.",
    keywords: ["permission", "approval", "always allow", "allowed commands", "shell", "read-only", "full control"],
    icon: "shield",
    component: Tools,
  },
  {
    id: "tool-groups",
    title: "Tool groups",
    group: "Agent",
    parent: "tools",
    description: "Which groups of tools a chat and the MCP server may call.",
    keywords: ["tools", "groups", "MCP", "claude code"],
    icon: "box",
    component: ToolGroups,
  },
  {
    id: "tool-list",
    title: "All tools",
    group: "Agent",
    parent: "tools",
    description: "Every tool with its contract, and what you override for it.",
    keywords: ["tools", "override", "contract", "risk", "allow", "deny"],
    icon: "list",
    component: ToolList,
  },
  {
    id: "turn-limits",
    title: "Limits",
    group: "Agent",
    parent: "tools",
    description: "How far one message may go.",
    keywords: ["max iterations", "silent rounds", "approval timeout", "turn"],
    icon: "sliders",
    component: TurnLimits,
  },
  {
    id: "agents",
    title: "Subagents",
    group: "Agent",
    description: "The profiles a subagent runs with, and how many of them work at once.",
    keywords: ["subagent", "agent", "profile", "background", "parallel", "explore", "task", "max concurrent"],
    icon: "talk",
    component: Subagents,
  },
  {
    id: "coders",
    title: "Coding agents",
    group: "Agent",
    parent: "coders",
    description: "Claude Code, Antigravity, OpenCode and Codex as workers for a programming job: which are installed, and the profiles (yours too) that say what a run may do.",
    keywords: ["coding", "claude code", "antigravity", "agy", "opencode", "codex", "programming", "coder", "implement", "profile"],
    icon: "terminal",
    component: Coders,
  },
  {
    id: "coder-limits",
    title: "Limits and worktrees",
    group: "Agent",
    parent: "coders",
    description: "For how long a run may go, where it works, when it tells you, and the conversations the tools kept.",
    keywords: ["time limit", "timeout", "binary", "login shell", "worktree", "notify", "history", "conversations"],
    icon: "sliders",
    component: CoderLimits,
  },
  {
    id: "ticket-plans",
    title: "Ticket plans",
    group: "Agent",
    parent: "coders",
    description: "A ready ticket planned by Claude Code, and the weekend self queue.",
    keywords: ["desk", "plan runs", "ticket", "self queue", "weekend", "model for builds"],
    icon: "list",
    component: TicketPlans,
  },
  {
    id: "coder-review",
    title: "Review and research",
    group: "Agent",
    parent: "coders",
    description: "Machine research by Claude Code, and the review of finished sessions.",
    keywords: ["research", "session review", "Anthropic", "machine"],
    icon: "shield",
    component: CoderReview,
  },
  {
    id: "workflows",
    title: "Workflows",
    group: "Agent",
    parent: "workflows",
    description: "The recipes a run follows: who plans, who builds, who reviews. Duplicate a shipped one, edit your own, and start a run on a schedule.",
    keywords: ["workflow", "run", "plan", "implement", "review", "schedule", "trigger", "worker", "step", "loop", "rounds"],
    icon: "list",
    component: Workflows,
  },
  {
    id: "workflow-sandbox",
    title: "Sandbox",
    group: "Agent",
    parent: "workflows",
    description: "What the checks and the workers of a project may read and reach.",
    keywords: ["sandbox", "bubblewrap", "network", "checks", "workers", "folders"],
    icon: "shield",
    component: WorkflowSandbox,
  },
  {
    id: "workflow-publish",
    title: "Publishing",
    group: "Agent",
    parent: "workflows",
    description: "What leaves this machine: pushed branches and watched pull requests, and the check commands you approved.",
    keywords: ["push", "branch", "pull request", "gh", "approval", "approved commands", "revoke"],
    icon: "globe",
    component: WorkflowPublish,
  },
  {
    id: "workflow-scorecard",
    title: "Scorecard",
    group: "Agent",
    parent: "workflows",
    description: "What your own runs recorded per role, worker and model, and what a backtest needs.",
    keywords: ["scorecard", "backtest", "tokens", "retries", "disk"],
    icon: "list",
    component: WorkflowScorecard,
  },
  {
    id: "tasks",
    title: "Automations",
    group: "Agent",
    description: "What a scheduled task does when it does not say: approvals, where the result goes, its time limit, and how many run at once.",
    keywords: ["tasks", "automations", "schedule", "timeout", "time limit", "deliver", "approval", "max concurrent", "cron"],
    icon: "bell",
    component: TasksSection,
  },
  {
    id: "hooks",
    title: "Hooks",
    group: "Agent",
    description: "Commands of your own that run when the agent starts a session, is asked something, calls a tool, answers or raises an alert.",
    keywords: ["hooks", "command", "script", "PreToolUse", "PostToolUse", "guard", "notify", "event", "decision"],
    icon: "shield",
    component: Hooks,
  },
  {
    id: "mcp",
    title: "MCP servers",
    group: "Agent",
    description: "Programs on this computer whose tools the agent may use. Every call asks like any other tool, and you decide which tools are on.",
    keywords: ["mcp", "model context protocol", "server", "tools", "stdio", "plugin", "extension", "jira", "github"],
    icon: "terminal",
    component: Mcp,
  },
  {
    id: "import",
    title: "Import",
    group: "Agent",
    description: "Bring your past sessions of Claude Code, ZCode and Copilot CLI into KAgent as conversations, in the folders they belong to.",
    keywords: ["import", "migrate", "migration", "claude code", "zcode", "copilot", "sessions", "history", "conversations", "projects"],
    icon: "box",
    component: ImportGuide,
  },
  {
    id: "projects",
    title: "Projects",
    group: "Work",
    parent: "projects",
    description: "The projects you added and the folders found under your project folders: name, coding agent profile, sessions and tickets.",
    keywords: ["project", "folder", "added", "available", "hidden", "unhide", "archived sessions", "roots"],
    icon: "folder",
    component: Projects,
  },
  {
    id: "project-rules",
    title: "Project rules",
    group: "Work",
    parent: "projects",
    description: "Which providers may receive a project's content: any, local only, or the ones you name.",
    keywords: ["privacy", "providers", "local only", "projects", "rule", "coding agents"],
    icon: "shield",
    component: ProjectRules,
  },
  {
    id: "time-tracker",
    title: "Time tracker",
    group: "Work",
    parent: "time-tracker",
    description: "Optional: record which window you work in, only on this machine, inside your work hours.",
    keywords: ["time", "tracking", "worklog", "timesheet", "privacy", "today", "keep days", "retention", "delete"],
    icon: "calendar",
    component: TimeTracker,
  },
  {
    id: "tracker-hours",
    title: "Work hours",
    group: "Work",
    parent: "time-tracker",
    description: "When time is recorded, and which folders and applications count as work.",
    keywords: ["work days", "hours", "work folders", "included applications", "exclusions", "excluded titles"],
    icon: "calendar",
    component: TrackerHours,
  },
  {
    id: "tracker-breaks",
    title: "Tickets and breaks",
    group: "Work",
    parent: "time-tracker",
    description: "The ticket the time goes to, when KAgent asks to switch, and break reminders.",
    keywords: ["current ticket", "switching", "breaks", "stretch", "eyes", "lunch", "end of day"],
    icon: "calendar",
    component: TrackerBreaks,
  },
  {
    id: "tracker-evidence",
    title: "Evidence",
    group: "Work",
    parent: "time-tracker",
    description: "What other tools on this machine kept about the day, read only when you switch a source on.",
    keywords: ["evidence", "git", "shell history", "browser history", "agent sessions", "huddles", "microphone"],
    icon: "calendar",
    component: TrackerEvidence,
  },
  {
    id: "tracker-jira",
    title: "Jira",
    group: "Work",
    parent: "time-tracker",
    description: "Read worklogs from Jira, and log or mirror by your own click.",
    keywords: ["jira", "acli", "API token", "work log files", "logging", "mirror"],
    icon: "calendar",
    component: TrackerJira,
  },
  {
    id: "calendar",
    title: "Calendar",
    group: "Work",
    parent: "calendar",
    description: "Google Calendar: the connection, and what KAgent may see and add.",
    keywords: ["calendar", "google", "events", "meeting", "schedule", "oauth", "koledar"],
    icon: "calendar",
    component: CalendarSection,
  },
  {
    id: "calendar-places",
    title: "Places and travel",
    group: "Work",
    parent: "calendar",
    description: "Places for events, and when to leave for them.",
    keywords: ["maps", "places", "travel", "home address", "leave by", "API key"],
    icon: "calendar",
    component: CalendarPlaces,
  },
  {
    id: "morning-report",
    title: "Morning report",
    group: "Work",
    parent: "calendar",
    description: "The report of the day, sent and spoken at its time.",
    keywords: ["morning report", "daily", "spoken", "telegram", "reminders", "weekends"],
    icon: "calendar",
    component: MorningReport,
  },
  {
    id: "watchers",
    title: "Watchers",
    group: "Watching",
    description: "When watchers hold back notifications that can wait.",
    keywords: ["quiet hours", "notifications", "alerts", "night"],
    icon: "bell",
    component: Watchers,
  },
  {
    id: "network",
    title: "Network",
    group: "Watching",
    description: "The MikroTik router KAgent reads to watch your home network: its address, a read-only user and the certificate it pins.",
    keywords: ["router", "mikrotik", "lan", "routeros", "traffic flow", "ipfix", "honeypot", "security"],
    icon: "shield",
    component: NetworkSection,
  },
  {
    id: "security-checks",
    title: "Security checks",
    group: "Watching",
    description: "Check your own code folders, websites and servers for weak spots. Off until you switch it on.",
    keywords: ["security", "scan", "vulnerability", "secrets", "leak", "repository", "website", "proof", "findings", "varnost", "pregled"],
    icon: "shield",
    component: SecurityChecks,
  },
  {
    id: "markets",
    title: "Markets",
    group: "Watching",
    parent: "markets",
    description: "Optional: a watchlist of coins and stocks with prices and news, told at once or in a digest, with the evidence. No orders, no forecasts.",
    keywords: ["stocks", "crypto", "watchlist", "finance", "currency", "holdings"],
    icon: "bell",
    component: MarketsSection,
  },
  {
    id: "market-feeds",
    title: "News and prices",
    group: "Watching",
    parent: "markets",
    description: "The news feeds that are read and where the prices come from.",
    keywords: ["news", "feeds", "RSS", "prices", "Kraken", "Alpha Vantage", "stock data key"],
    icon: "bell",
    component: MarketFeeds,
  },
  {
    id: "market-alerts",
    title: "Alerts",
    group: "Watching",
    parent: "markets",
    description: "What makes an event, how urgent it is and how you are told of it.",
    keywords: ["alerts", "urgency", "thresholds", "delivery", "headlines", "market rules"],
    icon: "bell",
    component: MarketAlerts,
  },
  {
    id: "browser",
    title: "Browser",
    group: "Connections",
    description: "The DevTools port and binary of the agent browser.",
    keywords: ["Brave", "Chrome", "DevTools", "port", "binary"],
    icon: "globe",
    component: BrowserSection,
  },
  {
    id: "web",
    title: "Web",
    group: "Connections",
    description: "The engines behind web_search, and the reader for pages that need a browser.",
    keywords: ["search", "web", "DuckDuckGo", "Brave", "SearXNG", "fetch", "engine", "reader", "browser", "captcha", "human check"],
    icon: "globe",
    component: WebSection,
  },
  {
    id: "telegram",
    title: "Telegram",
    group: "Connections",
    parent: "telegram",
    description: "Talk to KAgent from your phone: the bot and the chat paired with it.",
    keywords: ["bot", "BotFather", "token", "pairing", "chat", "phone"],
    icon: "talk",
    component: Telegram,
  },
  {
    id: "telegram-notices",
    title: "What is sent",
    group: "Connections",
    parent: "telegram",
    description: "Alerts, approvals, run progress and results that go to the chat.",
    keywords: ["notifications", "alerts", "approvals", "run progress", "morning report", "root actions"],
    icon: "talk",
    component: TelegramNotices,
  },
  {
    id: "telegram-voice",
    title: "Voice notes",
    group: "Connections",
    parent: "telegram",
    description: "Voice notes and audio files sent to the bot, and spoken replies.",
    keywords: ["voice notes", "audio", "voice replies", "speech"],
    icon: "talk",
    component: TelegramVoice,
  },
  {
    id: "remote-access",
    title: "Remote access",
    group: "Connections",
    parent: "remote-access",
    description: "Reach KAgent from a Paired device through the Gateway. Off unless you turn it on.",
    keywords: ["remote", "Android", "Gateway", "Gateway key", "vpn", "lan", "public"],
    icon: "shield",
    component: RemoteAccess,
  },
  {
    id: "remote-devices",
    title: "Paired devices",
    group: "Connections",
    parent: "remote-access",
    description: "The phones that may reach KAgent: pair one with a code, or revoke one.",
    keywords: ["phone", "pairing", "QR code", "paired device", "revoke", "Android"],
    icon: "shield",
    component: RemoteDevices,
  },
  {
    id: "outside-agents",
    title: "Agents",
    group: "Connections",
    description: "Other agents (Claude Code, Codex, Cursor) that ask KAgent: their tokens, what they may do, and what waits for you. Only you approve a change, here.",
    keywords: ["agent", "token", "claude code", "codex", "cursor", "mcp", "kagent command", "proposal", "approve", "outside"],
    icon: "bot",
    component: OutsideAgents,
  },
  {
    id: "home-assistant",
    title: "Home Assistant",
    group: "Connections",
    description: "Your own Home Assistant: see and control lights, heating, covers and more from a chat or by voice. Off until you switch it on.",
    keywords: ["home assistant", "smart home", "lights", "heating", "thermostat", "lock", "alarm", "garage", "blinds", "token", "hass", "dom", "luči"],
    icon: "box",
    component: HomeAssistant,
  },
  {
    id: "agent-secrets",
    title: "Secrets",
    group: "Agent",
    description: "Passwords and tokens you typed for the agent on a card. They are kept in this machine's keyring; here are their names, and you can delete them.",
    keywords: ["secret", "password", "token", "keyring", "api key", "credential", "geslo"],
    icon: "shield",
    component: AgentSecrets,
  },
  {
    id: "mail-watches",
    title: "Mailboxes",
    group: "Watching",
    description: "New mail of the senders you trust is read by a model and summarised for you, when your own mail server says the sender is proven. KAgent only reads the mailbox. Off until you switch a watch on.",
    keywords: ["mail", "email", "imap", "mailbox", "inbox", "sender", "watch", "trigger", "dmarc", "pošta"],
    icon: "bell",
    component: MailWatches,
  },
];

// What Back and Forward call a page.
nameSections(SECTIONS);

/** The order of the menu groups. A group without a page is not shown. */
export const GROUPS: SectionGroup[] = ["General", "Models and voice", "Agent", "Work", "Watching", "Connections"];

/** The page used last is kept here. */
export const REMEMBERED = "kagent.settings.section";

/** The page `id` names, else the one used last, else `general`. */
export function currentSection(id: string | null | undefined): Section {
  const remembered = localStorage.getItem(REMEMBERED);
  return SECTIONS.find((x) => x.id === id) ?? SECTIONS.find((x) => x.id === remembered) ?? SECTIONS[0];
}
