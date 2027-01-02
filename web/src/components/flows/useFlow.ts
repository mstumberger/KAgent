// What the composer does with a line when a workflow is involved (flows.md sections 1.3 and 1.4): the next message of a conversation
// with a chosen workflow, and `/run <workflow> <goal>`, start a run through `POST /api/runs` and are not sent as a message.
import { useRef, useState, type Dispatch, type SetStateAction } from "react";
import { runArg } from "../../commands";
import { getStore, patch, useStore } from "../../store";
import { errorMessage, runsApi } from "../../views/runs/api";
import { notify } from "../toasts";

/** A line that begins with a `/<name>` word: a command of the composer or a skill, never a goal. A path (`/home/x`) is not one. */
const COMMAND = /^\/[a-z0-9-]+(\s|$)/;

const NO_PROJECT = "This conversation has no project folder: attach one with /project <path>, then send again.";

export function useFlow(sessionId: string | null, setText: Dispatch<SetStateAction<string>>) {
  const s = useStore();
  const info = sessionId ? s.metas[sessionId] : undefined;
  const chosen = info?.workflow ?? null;
  // The sentence under the composer, of the conversation it was said in.
  const [refused, setRefused] = useState<{ session: string; text: string } | null>(null);
  const starting = useRef(false);

  /** True when the line was for a run (started, or refused with a sentence): it is then not a message. */
  const take = (text: string, attached: boolean): boolean => {
    if (!sessionId) return false;
    const refuse = (why: string) => setRefused({ session: sessionId, text: why });
    setRefused(null);
    const typed = runArg(text);
    let workflow = chosen ?? "";
    let goal = text.trim();
    if (typed !== null) {
      const m = /^(\S+)\s+(\S[\s\S]*)$/.exec(typed);
      if (!m) {
        refuse("Write /run <workflow> <goal>.");
        return true;
      }
      [, workflow, goal] = m;
    } else if (!chosen || COMMAND.test(goal)) {
      return false;
    }
    if (attached) {
      notify("A run takes text only: remove the attachments first.");
      return true;
    }
    const project = info?.project;
    if (!project) {
      refuse(NO_PROJECT);
      return true;
    }
    if (starting.current) return true;
    starting.current = true;
    setText("");
    runsApi
      .start({ workflow, project, goal, session: sessionId })
      .then(
        // The cards read the list again; the daemon's `runUpdated` does the same a moment later.
        () => patch({ runsTick: getStore().runsTick + 1 }),
        (e: unknown) => {
          setText((now) => now || text);
          refuse(errorMessage(e));
        },
      )
      .finally(() => {
        starting.current = false;
      });
    return true;
  };

  return { chosen, take, refusal: refused && refused.session === sessionId ? refused.text : "" };
}
