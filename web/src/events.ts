// WS client with reconnect; typed events mirroring kagent-core protocol.rs.

export type AgentEvent =
  | { type: "turnStarted"; sessionId: string; turnId: string; input: string }
  | { type: "textDelta"; sessionId: string; turnId: string; text: string }
  | { type: "reasoningDelta"; sessionId: string; turnId: string; text: string }
  | { type: "messageAppended"; sessionId: string; message: import("./api").Message }
  | { type: "toolCallStarted"; sessionId: string; turnId: string; callId: string; name: string; input: unknown; summary: string }
  | { type: "toolCallFinished"; sessionId: string; turnId: string; callId: string; name: string; status: string; output: string; durationMs: number }
  | { type: "approvalRequested"; requestId: string; sessionId: string; tool: string; summary: string; risk: string; reason: string; canRemember: boolean; privileged: boolean }
  | { type: "approvalResolved"; requestId: string; decision: string }
  | { type: "toolProgress"; sessionId: string; callId: string; text: string; phase: string; stoppable: boolean }
  | { type: "turnFinished"; sessionId: string; turnId: string; status: string; error?: string; usage: { inputTokens: number; outputTokens: number } }
  | { type: "sessionUpdated"; sessionId: string; title: string }
  | { type: "settingsChanged"; settings: unknown }
  | { type: "notice"; level: string; text: string; key?: string; sessionId?: string; kind?: "error" | "recovery" | "info"; action?: { label: string; path: string; body?: unknown }; actions?: { label: string; path: string; body?: unknown }[]; ms?: number }
  | { type: "hello"; version: string; pendingSecretRequests?: import("./secretCards").SecretCard[] }
  | { type: "alertRaised"; alert: unknown }
  | { type: "alertUpdated"; alert: unknown }
  | { type: "changeRecorded"; change: unknown }
  | { type: "liveStatus"; sessionId: string; status: string; detail: string }
  /** A frame of a voice session whose audio is the daemon's (voice-audio.md section 5): what `/live` would have sent. */
  | { type: "voiceFrame"; sessionId: string; frame: import("./voice/live").LiveEvent }
  | { type: "uiCommand"; command: string; args: unknown }
  | { type: "skillsChanged"; count: number }
  | { type: "todoUpdated"; sessionId: string; items: import("./api").TodoItem[] }
  /** The task file of a conversation was written (agent-loop.md E.5); empty text: it was removed. */
  | { type: "taskUpdated"; sessionId: string; text: string }
  /** What the last model request of a session carried, with the answer's count (context.md section 2). */
  | { type: "contextUsage"; sessionId: string; usage: import("./contextUsage").ContextUsage }
  /** The answer to a side question so far (side-question.md section 4); never part of the conversation. */
  | ({ type: "sideAnswer" } & import("./components/side/side").SideEvent)
  /** A deep research moved on or ended (research.md section 7). */
  | ({ type: "researchUpdated" } & import("./components/research/research").ResearchEvent)
  | { type: "planUpdated"; sessionId: string; active: boolean }
  /** The whole meta of a session whose model or effort changed (picker.md section 3). */
  | { type: "sessionMetaChanged"; sessionId: string; meta: import("./api").SessionMeta }
  | { type: "memoryChanged"; name: string; removed: boolean }
  | { type: "tasksChanged" }
  /** A ticket was created, changed or deleted (tickets.md section 4). */
  | { type: "ticketChanged"; key: string; project: string | null; removed: boolean }
  /** A workflow run or one of its tasks changed (workflows.md section 6); the view reads the run again. */
  | { type: "runUpdated"; runId: string; project: string; state: string; done: number; total: number }
  | { type: "taskRun"; taskId: string; run: { at: string; status: string; durationSec?: number; sessionId?: string; result?: string } }
  | { type: "telegramStatus"; status: string; detail: string }
  /** A browser extension was paired or revoked, or its switch changed (extension.md section 5). */
  | { type: "extensionChanged" }
  | { type: "remoteChanged" }
  /** An agent token or a proposal of an outside agent changed (agent-integration.md). */
  | { type: "agentsChanged" }
  /** The Google Calendar connection changed state (calendar.md section 7). */
  | { type: "calendarChanged"; state: string }
  /** The screen watch changed state, or (at most every 5 s) its looks and last note (screen-watch.md section 4); `watch.state` is `watching` while it runs. */
  | { type: "screenWatchChanged"; watch: import("./screenWatch").Watch }
  /** The time tracker started, stopped, paused, or its current ticket or question changed (time-tracker.md). */
  | { type: "trackerChanged" }
  /** A PDF needs its password (ocr.md section 12.10): a card in the conversation while `state` is `asked`. Never carries the password. */
  | { type: "mailWatchChanged" }
  | { type: "mailRead"; watch: string; session: string }
  | { type: "secretRequest"; sessionId: string; id: string; name: string; reason: string; replace: boolean; state: "asked" | "closed" | "failed" }
  | { type: "documentPassword"; sessionId: string; id: string; name: string; attempt: number; tries: number; state: "asked" | "closed" }
  /** The downloads of local models changed (local-models.md section 3). */
  | { type: "localModelsChanged"; pulls: import("./settings/local-models/api").Pull[] }
  /** The downloads of model files from the Hub changed (local-models.md section 11). */
  | { type: "modelDownloadsChanged"; downloads: import("./settings/local-models/library-api").Download[] }
  /** A move of Ollama's models to llama.cpp changed (local-models.md section 13D): the run as `GET /api/local-models/migrate/:id` answers it. */
  | { type: "ollamaMigrationChanged"; run: import("./settings/local-models/migrate-api").MigrateRun }
  /** The llama.cpp setup changed (local-models.md section 13F.9): read `GET /api/local-models/runtime` again. */
  | { type: "llamaSetupChanged" }
  /** An OCR engine was installed, removed or is being installed (ocr.md section 10.4): read `GET /api/ocr` again. */
  | { type: "ocrChanged" }
  /** The limits of a provider changed level, or its counters moved (usage.md section 4). */
  | { type: "usageChanged"; provider: string }
  /** A background shell task of `sessionId` changed status (work-windows.md section 3). */
  | { type: "backgroundTask"; taskId: string; sessionId: string; status: string }
  /** A media job of `sessionId` changed state (media.md section 9.2); `artifact` only with `done`. */
  | { type: "mediaJob"; jobId: string; sessionId: string; state: string; artifact?: string }
  /** A subagent of `sessionId` changed state (agents.md section 3). */
  | { type: "subagentUpdated"; sessionId: string; child: import("./settings/subagents/api").ChildView; status: import("./settings/subagents/api").ChildStatus };

type Handler = (ev: AgentEvent) => void;

export class EventStream {
  private ws: WebSocket | null = null;
  private handlers = new Set<Handler>();
  private closed = false;
  private retryMs = 1000;

  /** `wsUrl` asks a new one-time ticket for every connection (token-guard.md section 4.2): after a network break or a daemon
   * restart the next try asks again, with the same backoff, so nobody has to do anything. */
  start(wsUrl: () => Promise<string>) {
    this.closed = false;
    const retry = () => {
      if (!this.closed) {
        setTimeout(connect, this.retryMs);
        this.retryMs = Math.min(this.retryMs * 2, 15000);
      }
    };
    const connect = async () => {
      if (this.closed) return;
      let url: string;
      try {
        url = await wsUrl();
      } catch {
        retry();
        return;
      }
      if (this.closed) return;
      const ws = new WebSocket(url);
      this.ws = ws;
      ws.onmessage = (m) => {
        try {
          const ev = JSON.parse(m.data) as AgentEvent;
          this.handlers.forEach((h) => h(ev));
        } catch {
          // ignore malformed frames
        }
      };
      ws.onopen = () => {
        this.retryMs = 1000;
      };
      ws.onclose = () => retry();
    };
    void connect();
  }

  stop() {
    this.closed = true;
    this.ws?.close();
  }

  on(h: Handler): () => void {
    this.handlers.add(h);
    return () => this.handlers.delete(h);
  }
}

export const events = new EventStream();
