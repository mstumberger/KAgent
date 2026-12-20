// The panel (docs/specs/extension.md section 8.6): the capture, editable, before anything is sent. A small page of our own; it talks to
// the worker, never to the daemon, and holds no key.

import { bytes, el, kb } from "../shared/dom.ts";
import { MAX_BLOCKS, MAX_TEXT_BYTES, type Action, type Block, type CaptureBody, type Draft, type Projects, type SendResult, type ToWorker } from "../shared/types.ts";
import { ext } from "../shared/ext.ts";

type ProjectsReply = { ok: true; body: Projects } | { ok: false; code: string; message: string };


const ACTIONS: [Action, string][] = [
  ["ticket", "A ticket"],
  ["ticket_and_start", "A ticket, and start on it"],
  ["ask", "Ask now (no ticket)"],
  ["remember", "Remember (a memory to review)"],
];

async function ask<T>(m: ToWorker): Promise<T> {
  return (await ext.runtime.sendMessage(m)) as T;
}

async function main(): Promise<void> {
  const app = document.getElementById("app");
  if (!app) return;
  const params = new URLSearchParams(location.search);
  const draftId = params.get("draft") ?? "";
  const tabId = Number(params.get("tab") ?? "NaN");
  const kept = (await ext.storage.session.get(`draft:${draftId}`))[`draft:${draftId}`] as { draft: Draft; tabId: number } | undefined;
  if (!kept) {
    app.append(el("h1", { text: "Send to KAgent" }), el("p", { text: "This capture is gone. Use the extension again on the page." }));
    return;
  }
  const draft = kept.draft;
  const defaults = ((await ext.storage.local.get("defaults"))["defaults"] ?? {}) as { action?: Action; project?: string; lastProject?: string };
  const pr = await ask<ProjectsReply>({ type: "projects" });
  const info: Projects | null = pr.ok ? pr.body : null;

  const title = el("input", { type: "text", value: draft.title, maxlength: "200" });
  title.value = draft.title;
  const text = el("textarea", {});
  text.value = draft.markdown || draft.selection;
  const size = el("span", { class: "hint" });
  const note = el("textarea", { class: "note", placeholder: "What should KAgent do with this? (your words)" });
  const project = el("select", {});
  const names = ["Inbox", ...(info?.projects ?? [])];
  const first = defaults.lastProject || defaults.project || "Inbox";
  const ordered = [first, ...names.filter((n) => n !== first)].filter((n, i, a) => names.includes(n) && a.indexOf(n) === i);
  for (const n of ordered) project.append(el("option", { value: n, text: n }));
  const labels = el("input", { type: "text", placeholder: "labels, separated by commas" });
  const action = el("select", {});
  for (const [v, t] of ACTIONS) action.append(el("option", { value: v, text: t }));
  action.value = defaults.action ?? "ticket";
  const blocksBox = el("div", { class: "blocks" });
  const blocks: Block[] = [...draft.blocks];
  const cloud = el("div", { class: "cloud" });
  const seen = el("input", { type: "checkbox" });
  const wantImage = el("input", { type: "checkbox" });
  const imageRow = el("label", { class: "hint" }, wantImage, " Send the image itself (Ask now or start on it only)");
  const status = el("div", { class: "status", role: "status" });
  const send = el("button", { class: "primary", text: "Send" });

  const total = (): number => bytes(title.value) + bytes(text.value) + bytes(note.value) + blocks.reduce((n, b) => n + bytes(b.text) + bytes(b.markdown), 0);
  const startsTurn = (): boolean => action.value === "ticket_and_start" || action.value === "ask";
  const needsSeen = (): boolean => startsTurn() && !!info?.brain && !info.brain.local;

  const refresh = (): void => {
    const n = total();
    size.textContent = `${kb(n)} of ${kb(MAX_TEXT_BYTES)}`;
    size.className = n > MAX_TEXT_BYTES ? "hint over" : "hint";
    cloud.hidden = !needsSeen();
    cloud.textContent = "";
    if (needsSeen() && info?.brain) {
      cloud.append(el("div", { text: `This text goes to ${info.brain.provider} (cloud, model ${info.brain.model}).` }), el("label", {}, seen, " I have seen this and want it sent there"));
    }
    imageRow.hidden = !(draft.imageUrl && startsTurn());
    wantImage.disabled = !draft.imageData;
    if (draft.imageUrl && startsTurn() && !draft.imageData) imageRow.querySelector("input")?.setAttribute("title", "The page does not let the extension read this image: only its address is kept.");
    const bad = n > MAX_TEXT_BYTES || blocks.length > MAX_BLOCKS || (action.value === "ask" && !note.value.trim()) || (needsSeen() && !seen.checked);
    send.disabled = bad;
  };
  const drawBlocks = (): void => {
    blocksBox.textContent = "";
    blocks.forEach((b, i) => {
      blocksBox.append(
        el("div", { class: "block" }, el("span", { text: `${b.tag}: ${b.text.slice(0, 80).replace(/\s+/g, " ")}` }), el("button", { text: "Remove", "aria-label": `Remove block ${i + 1}`, onclick: () => { blocks.splice(i, 1); drawBlocks(); refresh(); } })),
      );
    });
    blocksBox.hidden = blocks.length === 0;
  };

  for (const e of [title, text, note, action, seen]) {
    e.addEventListener("input", refresh);
    e.addEventListener("change", refresh);
  }
  if (!info) {
    status.className = "status warn";
    status.textContent = !pr.ok && pr.code === "not_paired" ? "Not paired with KAgent yet. Open the options and type the code from Settings -> Browser." : "KAgent did not answer: the capture will be kept and sent when it does.";
  }

  const pick = el("button", { text: "Pick a part of the page", onclick: () => {
    void ext.storage.session.set({ [`draft:${draftId}`]: { draft: { ...draft, markdown: text.value, blocks }, tabId: kept.tabId } });
    void ask({ type: "startPicker", tabId: kept.tabId, draftId }).then(() => window.close());
  } });
  const options = el("button", { text: "Options", onclick: () => void ext.runtime.openOptionsPage() });

  send.addEventListener("click", () => {
    const body: CaptureBody = { kind: blocks.length && !text.value.trim() ? "blocks" : draft.kind, title: title.value.trim() || draft.title, url: draft.url, action: action.value as Action };
    if (text.value.trim()) body.markdown = text.value;
    if (draft.selection) body.selection = draft.selection;
    if (blocks.length) body.blocks = blocks;
    if (draft.fragmentUrl) body.fragmentUrl = draft.fragmentUrl;
    if (draft.linkUrl) body.linkUrl = draft.linkUrl;
    if (draft.imageUrl) body.imageUrl = draft.imageUrl;
    if (note.value.trim()) body.note = note.value.trim();
    if (project.value && project.value !== "Inbox") body.project = project.value;
    const ls = labels.value.split(",").map((s) => s.trim()).filter(Boolean);
    if (ls.length) body.labels = ls;
    if (needsSeen() && info?.brain && seen.checked) body.seenBy = info.brain.providerId;
    if (startsTurn() && wantImage.checked && draft.imageData) body.image = { dataBase64: draft.imageData };
    send.disabled = true;
    status.className = "status";
    status.textContent = "Sending...";
    void ask<SendResult>({ type: "send", body, tabId: Number.isFinite(tabId) ? tabId : null }).then((r) => {
      status.textContent = "";
      if (r.status === "sent") {
        status.className = "status ok";
        status.append(r.message);
        if (r.url) status.append(" ", el("a", { href: r.url, target: "_blank", rel: "noopener noreferrer", text: "Open in KAgent" }));
        void ext.storage.local.set({ defaults: { ...defaults, lastProject: project.value } });
      } else {
        status.className = r.status === "queued" ? "status warn" : "status err";
        status.append(r.message);
        send.disabled = false;
      }
    });
  });

  app.append(
    el("h1", { text: "Send to KAgent" }),
    el("label", {}, "Title", title),
    el("label", {}, "Text ", size, text),
    blocksBox,
    el("label", {}, "Your note", note),
    el("label", {}, "Project", project),
    el("label", {}, "Labels", labels),
    el("label", {}, "What to make of it", action),
    imageRow,
    cloud,
    el("div", { class: "row" }, send, pick, options),
    status,
  );
  drawBlocks();
  refresh();
}

void main();
