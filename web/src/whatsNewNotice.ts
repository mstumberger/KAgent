// The one-time notice "KAgent vN is installed" (whats-new.md section 7.4). The version the page last saw is kept in localStorage; nothing
// stored means the first run of a profile (or a suite): the version is saved silently and no toast shows. A different version shows ONE
// toast with a button to the page, then is saved. A daemon without the field (an older one, the mock of a suite) does nothing.
import { pushNotice } from "./components/toasts";

export const SEEN_KEY = "kagent.whatsNew.seen";

function read(): string | null {
  try {
    return localStorage.getItem(SEEN_KEY);
  } catch {
    return null;
  }
}

function save(version: string) {
  try {
    localStorage.setItem(SEEN_KEY, version);
  } catch {
    // no storage: nothing is remembered, so the next read is "first run" and no toast ever shows (never a repeated one)
  }
}

/** `open` shows the page (the store passes it, so this file needs nothing of the store). */
/** `a` is an older version than `b` (numbers, not text: v0.0.10 is newer than v0.0.9); a stored text that is no version counts as not older. */
function older(a: string, b: string): boolean {
  const n = (v: string) => (/^v(\d+)\.(\d+)\.(\d+)$/.exec(v) ?? []).slice(1).map(Number);
  const [x, y] = [n(a), n(b)];
  if (y.length !== 3) return false;
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] < y[i];
  return false;
}

export function noticeWhatsNew(installed: unknown, open: () => void) {
  if (typeof installed !== "string" || !/^v\d+\.\d+\.\d+$/.test(installed)) return;
  const seen = read();
  if (seen === installed) return;
  save(installed);
  if (seen === null || older(installed, seen)) return; // a first run, or a downgrade: remembered, no toast
  pushNotice({
    level: "info",
    kind: "info",
    key: "whats-new",
    text: `KAgent ${installed} is installed.`,
    ms: 12000,
    local: { label: "See what's new", run: open },
  });
}
