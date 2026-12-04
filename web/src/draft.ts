// The message being written survives the window: when the daemon closes a hidden window (footprint.md section 8) the page
// ends, and what was typed and not sent is written to the window's own profile (`localStorage`, never sent anywhere) and put
// back when the composer opens. A sent message clears it.

const KEY = "kagent.draft";
let waiting: string | null = null;
let timer = 0;

function write(text: string) {
  try {
    if (text) localStorage.setItem(KEY, text);
    else localStorage.removeItem(KEY);
  } catch {
    // no storage (a private window): the draft lives as long as the page
  }
}

/** The unsent text of the last window. */
export function loadDraft(): string {
  try {
    return localStorage.getItem(KEY) ?? "";
  } catch {
    return "";
  }
}

/** Write what is waiting now. */
export function flushDraft() {
  if (timer) window.clearTimeout(timer);
  timer = 0;
  if (waiting !== null) write(waiting);
  waiting = null;
}

/** The composer's text changed: written soon, and at once when the page is hidden or closing. */
export function saveDraft(text: string) {
  waiting = text;
  if (timer) window.clearTimeout(timer);
  timer = window.setTimeout(flushDraft, 300);
}

addEventListener("pagehide", flushDraft);
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "hidden") flushDraft();
});
