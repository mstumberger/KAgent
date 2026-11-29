// The toast after a send ("KA-31 created", with a link that opens it in KAgent), drawn into a closed shadow root.

import { createOverlay } from "./overlay.ts";

const SHOW_MS = 6000;
/** The only address a toast links to: KAgent's own window. */
const DAEMON = __DAEMON__;

export function showToast(text: string, url: string): void {
  const o = createOverlay();
  const box = document.createElement("div");
  box.className = "toast";
  box.setAttribute("role", "status");
  const span = document.createElement("span");
  span.textContent = text;
  box.appendChild(span);
  if (url.startsWith(`${DAEMON}/`)) {
    const a = document.createElement("a");
    a.textContent = "Open in KAgent";
    a.href = url;
    a.target = "_blank";
    a.rel = "noopener noreferrer";
    box.appendChild(a);
  }
  o.root.appendChild(box);
  setTimeout(() => o.remove(), SHOW_MS);
}
