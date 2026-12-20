// The options page (docs/specs/extension.md section 8.6): pairing, the defaults, the shortcut.

import { el } from "../shared/dom.ts";
import { DEFAULTS, type Action, type Defaults, type Status, type ToWorker } from "../shared/types.ts";
import { ext } from "../shared/ext.ts";

async function ask<T>(m: ToWorker): Promise<T> {
  return (await ext.runtime.sendMessage(m)) as T;
}

async function main(): Promise<void> {
  const app = document.getElementById("app");
  if (!app) return;
  const draw = async (): Promise<void> => {
    const st = await ask<Status>({ type: "status" });
    const d = { ...DEFAULTS, ...(((await ext.storage.local.get("defaults"))["defaults"] as Partial<Defaults> | undefined) ?? {}) };
    app.textContent = "";

    const code = el("input", { type: "text", inputmode: "numeric", maxlength: "6", placeholder: "6-digit code", "aria-label": "Pairing code", autocomplete: "off" });
    const msg = el("div", { class: "status", role: "status" });
    const pairBtn = el("button", { class: "primary", text: "Pair", onclick: () => {
      pairBtn.disabled = true;
      void ask<{ ok: boolean; message?: string }>({ type: "pair", code: code.value, name: "Browser extension" }).then((r) => {
        if (r.ok) return draw();
        msg.className = "status err";
        msg.textContent = r.message ?? "Pairing failed";
        pairBtn.disabled = false;
      });
    } });
    const pairing = el(
      "section",
      {},
      el("h2", { text: "Pairing" }),
      el("div", { text: st.paired ? `Paired with KAgent on ${st.daemon}.` : `Not paired. In KAgent open Settings, Browser, "Pair an extension", press "Show a code", and type it here (it is good for 2 minutes).`, class: st.paired ? "status ok" : "hint" }),
      el("div", { class: "hint" }, "Extension id: ", el("code", { text: st.extensionId })),
    );
    if (st.paired) {
      pairing.append(el("button", { text: "Forget the key here", onclick: () => void ask({ type: "unpair" }).then(draw) }), el("div", { class: "hint", text: "To stop the key working at all, revoke it in KAgent: Settings, Browser." }));
    } else pairing.append(el("div", { class: "row" }, code, pairBtn), msg);

    const action = el("select", { "aria-label": "Default action" });
    for (const [v, t] of [["ticket", "A ticket"], ["ticket_and_start", "A ticket, and start on it"], ["ask", "Ask now"], ["remember", "Remember"]] as [Action, string][]) action.append(el("option", { value: v, text: t }));
    action.value = d.action;
    const project = el("input", { type: "text", value: d.project, placeholder: "Inbox", "aria-label": "Default project for Quick ticket" });
    const saved = el("span", { class: "hint" });
    const defaults = el(
      "section",
      {},
      el("h2", { text: "Defaults" }),
      el("label", {}, "Action in the panel", action),
      el("label", {}, "Project for Quick ticket (a project's name; empty is the Inbox)", project),
      el("div", { class: "row" }, el("button", { text: "Save", onclick: () => void ext.storage.local.set({ defaults: { ...d, action: action.value, project: project.value.trim() } }).then(() => { saved.textContent = "Saved."; }) }), saved),
    );

    const shortcut = el(
      "section",
      {},
      el("h2", { text: "Shortcut" }),
      el("div", {}, "Alt+Shift+K opens the panel for the current page. To change it, open ", el("code", { text: "chrome://extensions/shortcuts" }), " (or brave://extensions/shortcuts) in the address bar: an extension cannot open that page itself."),
    );
    const queue = el(
      "section",
      {},
      el("h2", { text: "Waiting for KAgent" }),
      el("div", { text: st.queued ? `${st.queued} capture${st.queued === 1 ? "" : "s"} kept: they are sent when KAgent answers.` : "Nothing is waiting." }),
      st.queued ? el("button", { text: "Try now", onclick: () => void ask({ type: "flush" }).then(draw) }) : el("span"),
    );
    app.append(el("h1", { text: "KAgent extension" }), pairing, defaults, shortcut, queue);
  };
  await draw();
}

void main();
