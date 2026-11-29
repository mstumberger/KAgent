// Everything the extension draws into a page lives in one CLOSED shadow root (docs/specs/extension.md section 2): the page's scripts get
// the host element and nothing inside it (`shadowRoot` is null for a closed root), and the page's styles do not reach in. The reference
// to the root stays in this script's closure. Page text is only ever put in with `textContent`.

export interface Overlay {
  root: ShadowRoot;
  host: HTMLElement;
  remove(): void;
}

const STYLE = `
:host { all: initial; }
.box { position: fixed; box-sizing: border-box; border: 2px solid #f59e0b; background: rgba(245, 158, 11, 0.14); pointer-events: none; z-index: 1; }
.box.picked { border-color: #16a34a; background: rgba(22, 163, 74, 0.16); }
.bar { position: fixed; top: 12px; right: 12px; display: flex; gap: 8px; align-items: center; padding: 8px 10px; border-radius: 10px;
  background: #1f2937; color: #f9fafb; font: 13px/1.3 system-ui, sans-serif; box-shadow: 0 6px 24px rgba(0,0,0,.35); pointer-events: auto; z-index: 3; }
.bar button { font: inherit; border: 0; border-radius: 6px; padding: 4px 10px; cursor: pointer; background: #f59e0b; color: #111827; }
.bar button.quiet { background: #374151; color: #f9fafb; }
.hint { font-size: 12px; opacity: .8; }
.toast { position: fixed; right: 16px; bottom: 16px; max-width: 360px; padding: 10px 14px; border-radius: 10px; background: #111827; color: #f9fafb;
  font: 14px/1.4 system-ui, sans-serif; box-shadow: 0 6px 24px rgba(0,0,0,.35); pointer-events: auto; z-index: 3; }
.toast a { color: #fbbf24; margin-left: 8px; }
`;

export function createOverlay(): Overlay {
  const host = document.createElement("div");
  host.setAttribute("style", "all: initial !important; position: fixed !important; inset: 0 !important; z-index: 2147483647 !important; pointer-events: none !important;");
  const root = host.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  style.textContent = STYLE;
  root.appendChild(style);
  document.documentElement.appendChild(host);
  return { root, host, remove: () => host.remove() };
}
