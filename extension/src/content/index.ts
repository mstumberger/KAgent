// The content script (docs/specs/extension.md section 8.5): injected on demand into the tab the owner is using the extension in, never
// declared for a site. It reads what the owner selects or picks and hands it to the worker; it never holds the capture key and never
// calls the daemon.

import type { Draft, ToContent, ToWorker } from "../shared/types.ts";
import { startPicker } from "./picker.ts";
import { collect } from "./selection.ts";
import { showToast } from "./toast.ts";
import { ext } from "../shared/ext.ts";

const MARK = Symbol.for("kagent.content");
const g = globalThis as unknown as Record<symbol, boolean>;

function tell(m: ToWorker): void {
  void ext.runtime.sendMessage(m);
}

// The mark is set only once the listener is registered, so a start that failed is tried again by the next injection.
if (!g[MARK]) {
  ext.runtime.onMessage.addListener((message, sender, respond) => {
    if (sender.id !== ext.runtime.id) return;
    const m = message as ToContent;
    if (m.type === "collect") {
      void collect(m.ctx).then((d: Draft) => respond(d));
      return true;
    }
    if (m.type === "pick") {
      startPicker({ done: (blocks) => tell({ type: "picked", draftId: m.draftId, blocks }), cancel: () => tell({ type: "pickCancelled", draftId: m.draftId }) });
      respond({ ok: true });
      return;
    }
    if (m.type === "toast") {
      showToast(m.text, m.url);
      respond({ ok: true });
    }
    return;
  });
  g[MARK] = true;
}
