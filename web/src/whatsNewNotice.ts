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
    // no storage: the notice then comes again at the next start, which is harmless
  }
}

/** `open` shows the page (the store passes it, so this file needs nothing of the store). */
export function noticeWhatsNew(installed: unknown, open: () => void) {
  if (typeof installed !== "string" || !/^v\d+\.\d+\.\d+$/.test(installed)) return;
  const seen = read();
  if (seen === installed) return;
  save(installed);
  if (seen === null) return;
  pushNotice({
    level: "info",
    kind: "info",
    key: "whats-new",
    text: `KAgent ${installed} is installed.`,
    ms: 12000,
    local: { label: "See what's new", run: open },
  });
}
