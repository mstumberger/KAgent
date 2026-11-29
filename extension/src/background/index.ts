// The service worker (docs/specs/extension.md section 8.4): the menus, the calls with the key, the queue, the panel window and the toast.

import { DEFAULTS, type Action, type Block, type CaptureBody, type Draft, type SendResult, type Status, type ToContent, type ToWorker } from "../shared/types.ts";
import { DAEMON, pair, projects } from "./daemon.ts";
import { clearKey, getDefaults, getKey, setKey } from "./keys.ts";
import { IDS, make } from "./menus.ts";
import { clearQueue, count, flush, restoreBadge, send } from "./queue.ts";

const PANEL = "panel.html";

function isWeb(url: string | undefined): boolean {
  return !!url && /^https?:\/\//i.test(url);
}

async function flash(text: string): Promise<void> {
  await chrome.action.setBadgeText({ text });
  setTimeout(() => void restoreBadge(), 3000);
}

/** Put the content script into the tab the owner is using it in (`activeTab`), and ask it for what is on the page. */
async function collect(tabId: number, ctx: { selectionText?: string; linkUrl?: string; srcUrl?: string; wantImage?: boolean }): Promise<Draft | null> {
  try {
    await chrome.scripting.executeScript({ target: { tabId }, files: ["content.js"], world: "ISOLATED" });
    const draft = await chrome.tabs.sendMessage(tabId, { type: "collect", ctx: { selectionText: ctx.selectionText ?? "", linkUrl: ctx.linkUrl ?? "", srcUrl: ctx.srcUrl ?? "", wantImage: ctx.wantImage ?? false } } satisfies ToContent);
    return draft as Draft;
  } catch {
    return null;
  }
}

async function keepDraft(draft: Draft, tabId: number): Promise<string> {
  const id = crypto.randomUUID();
  await chrome.storage.session.set({ [`draft:${id}`]: { draft, tabId } });
  return id;
}

async function openPanel(draftId: string, tabId: number): Promise<void> {
  await chrome.windows.create({ url: chrome.runtime.getURL(`${PANEL}?draft=${draftId}&tab=${tabId}`), type: "popup", width: 460, height: 720 });
}

async function toast(tabId: number | null, text: string, url: string): Promise<void> {
  if (tabId === null) return;
  try {
    await chrome.tabs.sendMessage(tabId, { type: "toast", text, url } satisfies ToContent);
  } catch {
    await flash("OK");
  }
}

function bodyOf(draft: Draft, action: Action, project: string): CaptureBody {
  const body: CaptureBody = { kind: draft.kind, title: draft.title, url: draft.url, action };
  if (draft.markdown || draft.selection) {
    body.markdown = draft.markdown || draft.selection;
    body.selection = draft.selection;
  }
  if (draft.blocks.length) body.blocks = draft.blocks;
  if (draft.fragmentUrl) body.fragmentUrl = draft.fragmentUrl;
  if (draft.linkUrl) body.linkUrl = draft.linkUrl;
  if (draft.imageUrl) body.imageUrl = draft.imageUrl;
  if (project) body.project = project;
  return body;
}

async function quick(tab: chrome.tabs.Tab | undefined, ctx: Parameters<typeof collect>[1], kind: Draft["kind"]): Promise<void> {
  const tabId = tab?.id;
  if (tabId === undefined || !isWeb(tab?.url)) return flash("!");
  const draft = await collect(tabId, ctx);
  if (!draft) return flash("!");
  draft.kind = kind;
  const d = await getDefaults();
  const r = await send(bodyOf(draft, "ticket", d.project));
  await toast(tabId, r.status === "sent" ? r.message : r.status === "queued" ? `Kept: ${r.message}` : `Not sent: ${r.message}`, r.status === "sent" ? r.url : "");
}

async function panelFor(tab: chrome.tabs.Tab | undefined, ctx: Parameters<typeof collect>[1], kind: Draft["kind"]): Promise<void> {
  const tabId = tab?.id;
  if (tabId === undefined || !isWeb(tab?.url)) return flash("!");
  const draft = await collect(tabId, ctx);
  if (!draft) return flash("!");
  draft.kind = kind === "page" && draft.selection ? "selection" : kind;
  await openPanel(await keepDraft(draft, tabId), tabId);
}

async function startPicker(tabId: number, draftId: string): Promise<void> {
  await chrome.scripting.executeScript({ target: { tabId }, files: ["content.js"], world: "ISOLATED" });
  await chrome.tabs.sendMessage(tabId, { type: "pick", draftId } satisfies ToContent);
}

/** What a click on a menu entry does. The listener below and the `menu` message (our own pages only: the headless test) both come here. */
async function runMenu(id: string, ctx: { selectionText: string; linkUrl: string; srcUrl: string }, tab: chrome.tabs.Tab | undefined): Promise<void> {
  if (id === IDS.sendSelection) return panelFor(tab, ctx, "selection");
  if (id === IDS.quickSelection) return quick(tab, ctx, "selection");
  if (id === IDS.sendLink) return panelFor(tab, ctx, "link");
  if (id === IDS.quickLink) return quick(tab, ctx, "link");
  if (id === IDS.sendImage) return panelFor(tab, { ...ctx, wantImage: true }, "image");
  if (id === IDS.quickImage) return quick(tab, ctx, "image");
  if (id === IDS.sendPage) return panelFor(tab, ctx, "page");
  if (id === IDS.quickPage) return quick(tab, ctx, "page");
  if (id === IDS.pick && tab?.id !== undefined && isWeb(tab.url)) {
    const draft = await collect(tab.id, ctx);
    if (!draft) return flash("!");
    return startPicker(tab.id, await keepDraft(draft, tab.id));
  }
}

chrome.contextMenus.onClicked.addListener((info, tab) => {
  void runMenu(String(info.menuItemId), { selectionText: info.selectionText ?? "", linkUrl: info.linkUrl ?? "", srcUrl: info.srcUrl ?? "" }, tab);
});

chrome.action.onClicked.addListener((tab) => {
  void flush();
  void panelFor(tab, {}, "page");
});

chrome.runtime.onInstalled.addListener(() => {
  make();
  void restoreBadge();
});
chrome.runtime.onStartup.addListener(() => {
  void restoreBadge();
  void flush();
});

async function status(): Promise<Status> {
  return { paired: (await getKey()) !== null, extensionId: chrome.runtime.id, daemon: DAEMON, queued: await count() };
}

async function handle(m: ToWorker): Promise<unknown> {
  switch (m.type) {
    case "send": {
      const r: SendResult = await send(m.body);
      const d = await getDefaults();
      if (r.status === "sent" && m.body.project !== undefined) await chrome.storage.local.set({ defaults: { ...DEFAULTS, ...d, lastProject: m.body.project } });
      await toast(m.tabId, r.status === "sent" ? r.message : r.status === "queued" ? `Kept: ${r.message}` : `Not sent: ${r.message}`, r.status === "sent" ? r.url : "");
      return r;
    }
    case "projects": {
      void flush();
      return projects();
    }
    case "pair": {
      const r = await pair(m.code, m.name);
      if (r.ok) await setKey(r.body.key);
      return r.ok ? { ok: true } : { ok: false, message: r.message, code: r.code };
    }
    case "unpair":
      await clearKey();
      await clearQueue();
      return { ok: true };
    case "status":
      return status();
    case "startPicker":
      await startPicker(m.tabId, m.draftId);
      return { ok: true };
    case "picked": {
      const got = await chrome.storage.session.get(`draft:${m.draftId}`);
      const kept = got[`draft:${m.draftId}`] as { draft: Draft; tabId: number } | undefined;
      if (!kept) return { ok: false };
      const blocks: Block[] = m.blocks;
      kept.draft.blocks = blocks;
      kept.draft.kind = kept.draft.selection || kept.draft.markdown ? kept.draft.kind : "blocks";
      await chrome.storage.session.set({ [`draft:${m.draftId}`]: kept });
      await openPanel(m.draftId, kept.tabId);
      return { ok: true };
    }
    case "pickCancelled":
      return { ok: true };
    case "flush":
      return { sent: await flush() };
    case "menu":
      await runMenu(m.id, m.ctx, m.tab);
      return { ok: true };
  }
}

/** Messages from our own pages (the panel, the options) and from the content script of a tab; nothing else can reach the worker. */
chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id !== chrome.runtime.id) return;
  const m = message as ToWorker;
  // A page of ours (panel, options) has an address under the extension's own; the content script has the web page's.
  const fromPage = !!sender.url?.startsWith(chrome.runtime.getURL(""));
  const fromContent = !fromPage && sender.tab !== undefined;
  const contentTypes = new Set(["picked", "pickCancelled"]);
  if (!(contentTypes.has(m.type) ? fromContent : fromPage)) return;
  handle(m).then(respond, (e: unknown) => respond({ ok: false, message: e instanceof Error ? e.message : "error" }));
  return true;
});
