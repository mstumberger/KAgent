// What the store reads from the daemon and the events change too: the state, a conversation, its task text, its subagents. Split from store.ts. Every
// writer of these fields goes through here, so that an older answer never replaces newer state (reads.ts, api.md section 4).
import { api, type ApprovalRequest, type Message, type StateView, type TodoItem } from "./api";
import { getStore, patch, showView } from "./store";
import { voice } from "./voice/controller";
import { notify } from "./components/toasts";
import { noticeWhatsNew } from "./whatsNewNotice";
import { reuseMessages, withLate } from "./messages";
import { orderedReads } from "./reads";
import { agentsApi, type ChildView, type SessionInfo } from "./settings/subagents/api";

// ---------------------------------------------------------------- GET /api/state

interface Live {
  state: StateView;
  approvals: ApprovalRequest[];
  running: Set<string>;
}

const stateReads = orderedReads<Live>();

export async function refreshState() {
  try {
    const get = async () => {
      const state = await api.get<StateView>("/api/state");
      return { state, approvals: state.pendingApprovals, running: new Set(state.running) };
    };
    await stateReads.read("", get, ({ state, approvals, running }) => {
      patch({ state, approvals, running });
      tellVoice(state.settings);
      void voice.syncDaemon();
      noticeWhatsNew(state.whatsNew, () => showView("settings", "whats-new"));
    });
  } catch (e) {
    notify(`state failed: ${String(e)}`);
  }
}

function tellVoice(settings: StateView["settings"]) {
  voice.setSettingsVolume(settings.voice?.volume ?? 100);
  voice.setAudio(settings.voice?.audio);
}

/** Put settings into the state: what `settingsChanged` carries, or the answer of a save. */
export function applySettings(settings: StateView["settings"]) {
  stateReads.changed("", (v) => ({ ...v, state: { ...v.state, settings } }));
  const { state } = getStore();
  if (state) patch({ state: { ...state, settings } });
  tellVoice(settings);
}

/** Change the waiting cards (answered here or elsewhere, or dead with their daemon). */
export function changeApprovals(change: (approvals: ApprovalRequest[]) => ApprovalRequest[]) {
  stateReads.changed("", (v) => ({ ...v, approvals: change(v.approvals) }));
  patch({ approvals: change(getStore().approvals) });
}

/** A turn of session `id` started or ended. */
export function setRunning(id: string, on: boolean) {
  const change = (running: Set<string>) => {
    const next = new Set(running);
    if (on) next.add(id);
    else next.delete(id);
    return next;
  };
  stateReads.changed("", (v) => ({ ...v, running: change(v.running) }));
  patch({ running: change(getStore().running) });
}

// ---------------------------------------------------------------- GET /api/sessions/:id

interface Session {
  messages: Message[];
  todos: TodoItem[];
  planning: boolean;
  meta: SessionInfo;
  /** The messages whose events arrived while the answer was on its way. */
  late: Message[];
}

const sessionReads = orderedReads<Session>();

/** Read a conversation into the store without opening it; false when a later read of it was answered first. */
export function readSession(id: string): Promise<boolean> {
  const { messages, metas } = getStore();
  // How many messages the page had from a read: the answer holds at least these, so only what comes after them can be a late one.
  const known = id in metas ? messages[id]?.length : undefined;
  const get = async () => {
    const s = await api.get<{ meta: SessionInfo; messages: Message[] }>(`/api/sessions/${id}`);
    // The session's todo list comes with its meta (plan-todo.md section 1), as does what
    // tells the session of a subagent (agents.md section 6).
    return { messages: s.messages, todos: s.meta.todo ?? [], planning: s.meta.planning ?? false, meta: s.meta, late: [] };
  };
  return sessionReads.read(id, get, (s) => {
    const store = getStore();
    patch({
      messages: { ...store.messages, [id]: reuseMessages(store.messages[id], withLate(s.messages, s.late, known)) },
      // No list and none to clear: nothing changed, so the pane of a subagent does not read its detail twice.
      ...(s.todos.length > 0 || id in store.todos ? { todos: { ...store.todos, [id]: s.todos } } : {}),
      planning: { ...store.planning, [id]: s.planning },
      metas: { ...store.metas, [id]: s.meta },
    });
  });
}

export async function openSession(id: string) {
  patch({ activeSession: id });
  if (!(await readSession(id))) return; // the later read goes on with the rest
  // The children the daemon knows (a reload must not lose the running ones): its
  // registry, not the events of before.
  const children = () => agentsApi.children(id).then((r) => r.children);
  void childReads.read(id, children, (mine) => patch({ children: { ...getStore().children, [id]: mine } })).catch(() => {});
  void loadTaskText(id);
}

export function appendMessage(id: string, message: Message) {
  sessionReads.changed(id, (s) => ({ ...s, late: [...s.late, message] }));
  const { messages } = getStore();
  patch({ messages: { ...messages, [id]: [...(messages[id] ?? []), message] } });
}

export function setTodos(id: string, todos: TodoItem[]) {
  sessionReads.changed(id, (s) => ({ ...s, todos }));
  patch({ todos: { ...getStore().todos, [id]: todos } });
}

export function setPlanning(id: string, planning: boolean) {
  sessionReads.changed(id, (s) => ({ ...s, planning }));
  patch({ planning: { ...getStore().planning, [id]: planning } });
}

/** Change the meta of a session, when it was read. */
export function changeMeta(id: string, change: (meta: SessionInfo) => SessionInfo) {
  sessionReads.changed(id, (s) => ({ ...s, meta: change(s.meta) }));
  const { metas } = getStore();
  if (metas[id]) patch({ metas: { ...metas, [id]: change(metas[id]) } });
}

// ---------------------------------------------------------------- its task text and its subagents

const taskReads = orderedReads<string>();
const childReads = orderedReads<ChildView[]>();

/** The task file of a session (`GET /api/sessions/:id/task`); a session without one has the empty text. A failed read leaves the text as it is. */
export async function loadTaskText(id: string) {
  const get = () => api.get<{ text: string }>(`/api/sessions/${id}/task`).then((r) => r.text);
  await taskReads.read(id, get, (text) => patch({ taskText: { ...getStore().taskText, [id]: text } })).catch(() => {});
}

export function setTaskText(id: string, text: string) {
  taskReads.changed(id, () => text);
  patch({ taskText: { ...getStore().taskText, [id]: text } });
}

/** A subagent of session `id` started, got a slot, ended or was stopped (agents.md section 3). */
export function putChild(id: string, child: ChildView) {
  const put = (mine: ChildView[]) => (mine.some((c) => c.id === child.id) ? mine.map((c) => (c.id === child.id ? child : c)) : [...mine, child]);
  childReads.changed(id, put);
  const { children } = getStore();
  patch({ children: { ...children, [id]: put(children[id] ?? []) } });
}
