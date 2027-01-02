// `/goal <text>` of the composer (session-goal.md section 14): it sets the goal of the conversation and is never a message.
import { api, ApiError } from "./api";
import { notify } from "./components/toasts";

export const failed = (e: unknown) => notify(e instanceof ApiError ? e.message : "The goal could not be changed.");

/** What follows `/goal`: the goal, `""` for the bare command, or null when the line is not that command. */
export function goalArg(text: string): string | null {
  const m = /^\/goal(?:\s+(.*))?$/s.exec(text.trim());
  return m ? (m[1] ?? "").trim() : null;
}

/** `--turns N` before the goal: its limit of turns (1 to 50; the daemon checks it). */
export function goalParts(arg: string): { text: string; maxTurns?: number } {
  const m = /^--turns[ =](\d{1,3})\s+(.*)$/s.exec(arg);
  return m ? { text: m[2].trim(), maxTurns: Number(m[1]) } : { text: arg };
}

/** `/goal [--turns N] <text>` sets the goal of `session`; true when the line was that command (it is never a message). */
export function goalCommand(session: string, text: string): boolean {
  const goal = goalArg(text);
  if (goal === null) return false;
  const asked = goalParts(goal);
  if (!asked.text || asked.text.startsWith("--turns")) notify("Type the goal after /goal, for example: /goal get the tests green. A limit of turns goes first: /goal --turns 20 get the tests green.");
  else void api.put(`/api/sessions/${encodeURIComponent(session)}/goal`, asked).catch(failed);
  return true;
}
