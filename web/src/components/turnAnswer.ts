import type { Message } from "../api";

/** The conversation ends with an answer in words: the last stored message is the assistant's and has text (a turn stopped at its request
 *  limit ends with the model's words and the daemon's account, context.md section 5). A note of the daemon after it does not count. */
export function endsWithAnswer(messages: readonly Message[]): boolean {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.via === "note") continue;
    return m.role === "assistant" && m.content.trim() !== "";
  }
  return false;
}
