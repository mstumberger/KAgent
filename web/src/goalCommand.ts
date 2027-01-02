// `/goal <text>` of the composer (session-goal.md section 14): it sets the goal of the conversation and is never a message.
import { api, ApiError } from "./api";
import { notify } from "./components/toasts";

export const failed = (e: unknown) => notify(e instanceof ApiError ? e.message : "The goal could not be changed.");

/** What follows `/goal`: the goal, `""` for the bare command, or null when the line is not that command. */
export function goalArg(text: string): string | null {
  const m = /^\/goal(?:\s+(.*))?$/s.exec(text.trim());
  return m ? (m[1] ?? "").trim() : null;
}

/** `/goal <text>` sets the goal of `session`; true when the line was that command (it is never a message). */
export function goalCommand(session: string, text: string): boolean {
  const goal = goalArg(text);
  if (goal === null) return false;
  if (!goal) notify("Type the goal after /goal, for example: /goal get the tests green.");
  else void api.put(`/api/sessions/${encodeURIComponent(session)}/goal`, { text: goal }).catch(failed);
  return true;
}
