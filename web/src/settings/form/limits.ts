// The checks of the typed fields (ui-settings.md section 27). Pure: no React, no store.

/** "" when `text` is a whole number from `lo` to `hi`, else why not, in the daemon's words. */
export function numberProblem(text: string, lo: number, hi: number): string {
  const t = text.trim();
  const n = Number(t);
  return /^-?\d+$/.test(t) && n >= lo && n <= hi ? "" : `must be between ${lo} and ${hi}`;
}

const TIME = /^([01]?\d|2[0-3]):[0-5]\d$/;

/** "" when `text` is a time of day (`7:00` or `07:00`), else why not. */
export function timeProblem(text: string): string {
  return TIME.test(text.trim()) ? "" : "must be a time, HH:MM";
}

/** `7:00` as `07:00`; anything that is not a time stays as it is. */
export function padTime(text: string): string {
  const t = text.trim();
  return TIME.test(t) ? t.padStart(5, "0") : t;
}

/** `7:00-9:00` as two padded times, or null when it is not a range. */
export function parseRange(s: string): { from: string; to: string } | null {
  const parts = s.split("-");
  if (parts.length !== 2 || parts.some((p) => timeProblem(p))) return null;
  return { from: padTime(parts[0]), to: padTime(parts[1]) };
}

/** Always `HH:MM-HH:MM` for two times; a time that is missing stays empty, so the range is then not one. */
export function joinRange(r: { from: string; to: string }): string {
  return `${padTime(r.from)}-${padTime(r.to)}`;
}
