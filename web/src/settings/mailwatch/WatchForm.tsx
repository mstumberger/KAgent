// The form of one mailbox watch (mail-watch.md section 10): the fields of section 2 in words, per sender its tools as checkboxes with
// the sentence of each, and the model with its warning. Saving sends the whole form; the password has its own field and route.
import { useState } from "react";
import ChooserField from "../../components/chooser/ChooserField";
import type { PickerModel } from "../../picker";
import NumberField from "../form/NumberField";
import { Field, GroupCard } from "../ui";
import { CHANNELS, TOOLS, type WatchForm as Form } from "./api";

type Props = { initial: Form; models: PickerModel[]; busy: boolean; isNew: boolean; onSave: (form: Form) => void; onCancel?: () => void };

/** The wait as typed; what is no number keeps the wait that stands (0 would read every message as it comes). */
function wait(typed: string, stands: number): number {
  const n = Number(typed);
  return typed.trim() !== "" && Number.isFinite(n) ? n : stands;
}

export default function WatchForm({ initial, models, busy, isNew, onSave, onCancel }: Props) {
  const [f, setF] = useState<Form>(initial);
  const account = (patch: Partial<Form["account"]>) => setF((d) => ({ ...d, account: { ...d.account, ...patch } }));
  const sender = (i: number, patch: Partial<Form["senders"][number]>) => setF((d) => ({ ...d, senders: d.senders.map((s, k) => (k === i ? { ...s, ...patch } : s)) }));
  const toggleTool = (i: number, tool: string, on: boolean) => sender(i, { tools: on ? [...f.senders[i].tools, tool] : f.senders[i].tools.filter((t) => t !== tool) });
  const toTelegram = f.deliver.includes("telegram");
  const reads = f.senders.some((s) => s.tools.some((t) => TOOLS.some((k) => k.name === t && !k.writes)));
  return (
    <form
      className="mw-form"
      aria-label={isNew ? "New mailbox watch" : `Mailbox watch ${initial.name}`}
      onSubmit={(e) => {
        e.preventDefault();
        onSave({ ...f, senders: f.senders.map((s) => ({ ...s, address: s.address.trim() })) });
      }}
    >
      <GroupCard title="The mailbox" description="KAgent only reads: it never sends, deletes, moves or marks a message. The connection is IMAP over TLS on port 993, nothing else.">
        <Field label="Name" hint="Small letters, digits and hyphens.">
          <input value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} aria-label="Name" required />
        </Field>
        <Field label="Mail server" hint="The IMAP server's name, for example imap.example.com.">
          <input value={f.account.host} onChange={(e) => account({ host: e.target.value })} aria-label="Mail server" required />
        </Field>
        <Field label="User">
          <input value={f.account.user} onChange={(e) => account({ user: e.target.value })} aria-label="User" autoComplete="off" required />
        </Field>
        <Field label="Folder">
          <input value={f.account.mailbox} onChange={(e) => account({ mailbox: e.target.value })} aria-label="Folder" required />
        </Field>
        <Field label="Ask every (seconds)" hint="60 to 3600. Used when the server does not tell of new mail by itself.">
          <NumberField value={String(f.account.pollSeconds)} lo={60} hi={3600} unit="s" ariaLabel="Ask every, seconds" onChange={(v) => account({ pollSeconds: Number(v) || 0 })} />
        </Field>
      </GroupCard>
      <GroupCard title="Proof of the sender" description="A message is read only when your own mail server says its sender is proven (dmarc=pass). This is the word of your mail server: a server that adds no such line of its own lets a forged one pass. Check shows what your server adds.">
        <Field label="Your mail server's name in that line" hint="The name at the start of the Authentication-Results line your server adds, for example mx.example.com.">
          <input value={f.auth.server} onChange={(e) => setF({ ...f, auth: { server: e.target.value } })} aria-label="Server name of the proof" required />
        </Field>
      </GroupCard>
      <GroupCard title="Senders you trust" description="Only a whole address. What a message of that sender may make KAgent do is what you tick here, and nothing else. With nothing ticked the message is only summarised.">
        {f.senders.map((s, i) => (
          <fieldset className="mw-sender" key={i}>
            <div className="mw-sender-head">
              <input value={s.address} onChange={(e) => sender(i, { address: e.target.value })} aria-label={`Sender ${i + 1}`} placeholder="name@example.org" required />
              <button type="button" disabled={f.senders.length === 1} onClick={() => setF({ ...f, senders: f.senders.filter((_, k) => k !== i) })}>
                Remove
              </button>
            </div>
            {TOOLS.map((t) => (
              <label className="mw-tool" key={t.name}>
                <input type="checkbox" checked={s.tools.includes(t.name)} onChange={(e) => toggleTool(i, t.name, e.target.checked)} />
                <span>
                  {t.says}
                  {t.writes ? " (writes)" : ""}
                </span>
              </label>
            ))}
          </fieldset>
        ))}
        <button type="button" disabled={f.senders.length >= 20} onClick={() => setF({ ...f, senders: [...f.senders, { address: "", tools: [] }] })}>
          Add a sender
        </button>
      </GroupCard>
      <GroupCard title="The reading" description="The message is a stranger's text. The model gets it in a marked block with your instruction, and nothing of your conversations, memory, files or settings.">
        <Field label="What to do with a message">
          <textarea value={f.what} onChange={(e) => setF({ ...f, what: e.target.value })} aria-label="What to do with a message" rows={3} required />
        </Field>
        <Field label="Model" hint="The text of the message is sent to this model's provider. A hosted model means your mail leaves this machine.">
          <ChooserField ariaLabel="Model of the watch" models={models} value={f.model ?? ""} none={{ label: "No model (the watch stays off)" }} keptHint={() => "the providers no longer list it"} onChange={(model) => setF({ ...f, model: model || null })} />
        </Field>
        <Field label="At most a day" hint="Messages read in one day; the rest are listed as not read.">
          <NumberField value={String(f.policy.maxPerDay)} lo={1} hi={200} ariaLabel="At most a day" onChange={(v) => setF({ ...f, policy: { ...f.policy, maxPerDay: Number(v) || 0 } })} />
        </Field>
        <Field label="Wait between two readings (seconds)" hint="0 to 604800 (a week). 0 reads every message as it comes.">
          <NumberField value={String(f.policy.cooldownSec)} lo={0} hi={604800} unit="s" ariaLabel="Wait between two readings, seconds" onChange={(v) => setF({ ...f, policy: { ...f.policy, cooldownSec: wait(v, f.policy.cooldownSec) } })} />
        </Field>
        <Field label="Read of a message at most (bytes)" hint="2000 to 100000. A longer message is cut and the answer says so.">
          <NumberField value={String(f.maxBytes)} lo={2000} hi={100000} ariaLabel="Read of a message at most, bytes" onChange={(v) => setF({ ...f, maxBytes: Number(v) || 0 })} />
        </Field>
      </GroupCard>
      <GroupCard title="Where the answer goes" description="The answer is always kept in the watch's own conversation, Mail: and its name.">
        {CHANNELS.map((c) => (
          <label className="mw-channel" key={c.name}>
            <input type="checkbox" checked={f.deliver.includes(c.name)} onChange={(e) => setF({ ...f, deliver: e.target.checked ? [...f.deliver, c.name] : f.deliver.filter((d) => d !== c.name) })} />
            <span>{c.says}</span>
          </label>
        ))}
        {toTelegram && reads && <p className="mw-note" data-testid="mw-telegram-reads">A sender here may read your calendar, tickets or memories: what the reader looks up may be in the answer, and so go to Telegram.</p>}
      </GroupCard>
      <div className="row">
        <button className="primary" type="submit" disabled={busy}>
          {isNew ? "Add the watch" : "Save"}
        </button>
        {onCancel && (
          <button type="button" disabled={busy} onClick={onCancel}>
            Cancel
          </button>
        )}
      </div>
    </form>
  );
}
