// Draws the name dialog for the request in `edit.ts` and makes the fork. One of it stands in the chat, so the dialog is never
// inside a bubble. After a fork the new conversation opens; after an edit its text is sent there as a normal message.
import { postFork } from "../../sessionApi";
import { getStore, openSession, refreshSessions, sendMessage } from "../../store";
import { notify } from "../toasts";
import NameDialog from "./NameDialog";
import { askName, stopEdit, useForkRequest, type ForkRequest } from "./edit";

async function make(r: ForkRequest, name: string) {
  const made = await postFork(r.session, r.index, name, r.edit);
  await refreshSessions();
  await openSession(made.session.id);
  askName(null);
  if (!r.edit) return;
  stopEdit();
  // The composer was holding the text; the message is in the new conversation now.
  window.dispatchEvent(new CustomEvent("kagent-composer", { detail: "" }));
  if (getStore().activeSession !== made.session.id) return;
  sendMessage(r.text).catch((e: unknown) => {
    window.dispatchEvent(new CustomEvent("kagent-composer", { detail: r.text }));
    notify(e instanceof Error ? e.message : String(e));
  });
}

export default function ForkHost() {
  const r = useForkRequest();
  if (!r) return null;
  return (
    <NameDialog
      title={r.edit ? "Edit and continue" : "Fork from here"}
      initial={r.proposal}
      confirm={r.edit ? "Continue" : "Fork"}
      onAccept={(name) => make(r, name)}
      onCancel={() => askName(null)}
    />
  );
}
