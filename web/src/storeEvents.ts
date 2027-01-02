// The events of the daemon, applied to the store, and the start of the window. Split from
// getStore().ts, which holds the state and its actions.
import { api, type LastTurn, type StateView } from "./api";
import { quiet } from "./router/quiet";
import { events, type AgentEvent } from "./events";
import { voice } from "./voice/controller";
import { appendReasoning, appendText, clearStream, clearText } from "./stream";
import { notify, pushNotice } from "./components/toasts";
import { setWaitingStatus, startWaiting, stopWaiting } from "./waiting";
import { refreshWatch, watchChanged } from "./screenWatch";
import { refreshTracker } from "./tracker";
import { readUsage } from "./usageLine";
import { contextEvent } from "./contextUsage";
import { onSideAnswer } from "./components/side/side";
import { onResearch } from "./components/research/research";
import { onResume } from "./idle";
import { onBackgroundTask } from "./components/work/state";
import { onToolProgress } from "./rootProgress";
import { onMediaJob } from "./mediaJobs";
import { onSecretRequest, setSecretCards } from "./secretCards";
import {
  appendMessage,
  changeApprovals,
  changeMeta,
  putChild,
  setPlanning,
  setRunning,
  setTaskText,
  setTodos,
} from "./storeReads";
import {
  applyMeta,
  applySettings,
  getStore,
  openSession,
  patch,
  refreshModels,
  refreshSessions,
  refreshSkills,
  refreshState,
} from "./store";

const set = patch;

export function handleEvent(ev: AgentEvent) {
  switch (ev.type) {
    case "hello": {
      // The daemon just started (or restarted): its subagent registry begins empty and
      // every pending card died with it. Clear the window's copies and re-read both
      // (agents.md section 6): a card the window still shows is a zombie, answering it
      // would answer "already resolved or expired".
      set({ children: {} });
      changeApprovals(() => []);
      // The secret cards that wait in the daemon now: a page loaded again gets them back, a restarted daemon has none.
      setSecretCards(ev.pendingSecretRequests);
      void refreshSessions();
      void refreshState();
      break;
    }
    case "messageAppended": {
      clearText(ev.sessionId);
      appendMessage(ev.sessionId, ev.message);
      break;
    }
    case "reasoningDelta": {
      stopWaiting(ev.sessionId);
      appendReasoning(ev.sessionId, ev.text);
      break;
    }
    case "alertRaised":
    case "alertUpdated":
      set({ alertsTick: getStore().alertsTick + 1 });
      void refreshState();
      break;
    case "ticketChanged":
      set({ ticketsTick: getStore().ticketsTick + 1 });
      break;
    case "runUpdated":
      set({ runsTick: getStore().runsTick + 1 });
      break;
    case "changeRecorded":
      set({ changesTick: getStore().changesTick + 1 });
      break;
    case "toolCallStarted":
      stopWaiting(ev.sessionId);
      break;
    case "textDelta": {
      stopWaiting(ev.sessionId);
      appendText(ev.sessionId, ev.text);
      break;
    }
    case "turnStarted": {
      // The end of the turn before is gone, and the chat says what it waits for (api.md section 21).
      const st = getStore();
      const meta = st.metas[ev.sessionId];
      const chosen =
        meta?.model && st.models?.some((m) => m.ref === meta.model)
          ? meta.model
          : "";
      const asked = chosen || String(st.state?.settings.chatModel ?? "");
      startWaiting(ev.sessionId, ev.turnId, asked);
      // `running` is never drawn; it keeps the model for the end of the turn.
      const lastTurn = {
        turnId: ev.turnId,
        status: "running" as const,
        model: asked,
        at: new Date().toISOString(),
      };
      setRunning(ev.sessionId, true);
      changeMeta(ev.sessionId, (m) => ({ ...m, lastTurn }));
      break;
    }
    case "turnFinished": {
      clearStream(ev.sessionId);
      stopWaiting(ev.sessionId);
      // The chat draws the end under the last message at once; the reload below brings the daemon's own `lastTurn` (api.md section 21).
      const end = {
        turnId: ev.turnId,
        status: ev.status as LastTurn["status"],
        error: ev.error?.slice(0, 300),
        at: new Date().toISOString(),
      };
      setRunning(ev.sessionId, false);
      changeMeta(ev.sessionId, (m) => ({
        ...m,
        lastTurn: { ...end, model: m.lastTurn?.model ?? "" },
      }));
      // Reload the finished history of the open chat. Another session's turn (a subagent's,
      // a task's) ends without opening that session here.
      if (ev.sessionId === getStore().activeSession)
        void openSession(ev.sessionId);
      void refreshSessions();
      break;
    }
    case "approvalRequested": {
      void refreshState();
      break;
    }
    case "toolProgress":
      onToolProgress(ev);
      break;
    case "approvalResolved": {
      changeApprovals((all) => all.filter((a) => a.requestId !== ev.requestId));
      void refreshState();
      break;
    }
    case "sessionUpdated":
      void refreshSessions();
      break;
    case "todoUpdated":
      // The agent wrote the list, or the daemon stored what the panel sent.
      setTodos(ev.sessionId, ev.items);
      break;
    case "taskUpdated":
      setTaskText(ev.sessionId, ev.text);
      break;
    case "contextUsage":
      // The ring of the composer and its card (context.md section 3): kept outside the store, per session.
      contextEvent(ev.usage);
      break;
    case "sideAnswer":
      onSideAnswer(ev);
      break;
    case "secretRequest":
      onSecretRequest(ev);
      // The page had "taken" for the value; the keyring then refused it or did not confirm it, so it may or may not hold it.
      // Said here, without the value (the page never kept it).
      if (ev.state === "failed")
        notify(
          `The secret ${ev.name} was not stored for sure: the keyring refused it or did not confirm it. Ask the agent to request it again.`,
        );
      break;
    case "researchUpdated":
      onResearch(ev);
      break;
    case "planUpdated":
      // The session entered or left plan mode (the agent, an approval, "Cancel plan").
      setPlanning(ev.sessionId, ev.active);
      break;
    case "sessionMetaChanged":
      applyMeta(ev.sessionId, ev.meta);
      break;
    case "subagentUpdated":
      putChild(ev.sessionId, { ...ev.child, status: ev.status });
      break;
    case "backgroundTask":
      onBackgroundTask(ev.sessionId);
      break;
    case "mediaJob":
      onMediaJob(ev);
      break;
    case "voiceFrame":
      voice.onFrame(ev.sessionId, ev.frame);
      break;
    case "settingsChanged":
      // The event carries the whole settings (the answer of PUT /api/settings): no
      // second GET /api/state.
      if (getStore().state && ev.settings && typeof ev.settings === "object")
        applySettings(ev.settings as StateView["settings"]);
      else void refreshState();
      void refreshTracker();
      break;
    case "screenWatchChanged":
      // Only the daemon says whether a watch runs: any state but `watching` is the end.
      watchChanged(ev.watch);
      break;
    case "trackerChanged":
      void refreshTracker();
      break;
    case "notice": {
      // The status line of a turn is drawn in the chat, where the answer will appear (notices.md section 6).
      const status = /^turn:(.+):status$/.exec(ev.key ?? "");
      if (status && ev.sessionId)
        setWaitingStatus(ev.sessionId, status[1], ev.text);
      else pushNotice(ev);
      break;
    }
    case "tasksChanged":
    case "taskRun":
      // A task was added, changed, claimed or finished (automations.md section 3): Tasks reads the list again.
      set({ tasksTick: getStore().tasksTick + 1 });
      break;
    case "usageChanged":
      // The limits or the counters of a provider moved (usage.md section 4): the rings and the cards read again.
      void readUsage();
      break;
    case "skillsChanged":
      // A skill was written, removed or switched: Skills reads the list again.
      set({ skillsTick: getStore().skillsTick + 1 });
      void refreshSkills();
      break;
    default:
      break;
  }
}

/** The page was idle (hidden, its timers stopped: idle.ts) and is shown again: read what the daemon did meanwhile, over the routes the page reads at its start. */
export function catchUp(idleMs: number) {
  if (idleMs < 5000) return; // a blink: the events kept arriving
  void refreshState().then(() => refreshTracker());
  void refreshWatch();
  void readUsage();
  void refreshSessions();
  const open = getStore().activeSession;
  if (open) void openSession(open);
}

export function init() {
  onResume(catchUp);
  events.on(handleEvent);
  events.start(() => api.socketUrl("events"));
  void refreshWatch();
  // The tracker is asked only when the settings say it is on: a window of an owner who never switched it on never asks.
  void refreshState().then(() => refreshTracker());
  void refreshSkills();
  void refreshModels(true);
  void readUsage();
  // The place the address named is open already (router/router.ts); this opens the latest conversation when it named none.
  void refreshSessions().then(() => {
    if (!getStore().activeSession && getStore().sessions.length > 0) {
      // Continue the most recent conversation (voice too) instead of starting a new one.
      const latest = [...getStore().sessions].sort((a, b) =>
        String(b.updatedAt).localeCompare(String(a.updatedAt)),
      )[0];
      quiet(() => void openSession(latest.id));
    }
  });
}
