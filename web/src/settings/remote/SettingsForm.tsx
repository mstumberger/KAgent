// `settings.remote` (remote.md section 3.1) as a form: a draft that is saved by one button. The daemon runs the Gateway's own check and
// saves nothing it refuses. The acknowledgement of mode public starts empty every time: only the owner types it. Before the first save the
// address is the one the daemon suggests for the mode; it is stored by Save only.
import { useRef, useState, type FormEvent } from "react";
import Select from "../Select";
import AddressField, { suggested } from "./AddressField";
import { GroupCard, Row } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import { reason, remoteApi, type Mode, type RemoteSettings, type RemoteView } from "./api";
import FormField from "./FormField";
import { ACKNOWLEDGEMENT, fieldOf, NO_KEY, publicWarning, type FieldName } from "./sentences";

const draftOf = (s: RemoteSettings) => ({
  mode: s.mode,
  port: String(s.port),
  advertise: s.advertise,
  pairingAddress: s.pairingAddress,
  pairingPort: String(s.pairingPort),
  certFile: s.certFile,
  keyFile: s.keyFile,
});

type Draft = ReturnType<typeof draftOf>;

/** What is no whole number goes as 0: the daemon refuses it and names the field. */
const whole = (text: string) => (/^\d+$/.test(text.trim()) ? Number(text) : 0);

/** The part of the section a save sends. A mode other than public clears the acknowledgement, so it is typed again the next time. */
function patchOf(draft: Draft, address: string, saved: Mode, typed: string): Partial<RemoteSettings> {
  const patch: Partial<RemoteSettings> = { ...draft, address, port: whole(draft.port), pairingPort: whole(draft.pairingPort) };
  if (draft.mode !== "public") patch.publicAcknowledgement = "";
  else if (saved !== "public" || typed) patch.publicAcknowledgement = typed;
  return patch;
}

export default function SettingsForm({ view, reload }: { view: RemoteView; reload: () => void }) {
  const [draft, setDraft] = useDraft(draftOf(view.settings));
  const [kept, setKept] = useDraft(view.settings.address);
  // Typed, chosen or cleared by the owner: from then on the field is theirs.
  const [touched, setTouched] = useState(false);
  const candidates = view.candidates ?? [];
  const address = touched || view.settings.address ? kept : suggested(candidates, draft.mode);
  const setAddress = (value: string) => {
    setTouched(true);
    setKept(value);
  };
  const [typed, setTyped] = useState("");
  const [refusal, setRefusal] = useState<{ sentence: string; field: FieldName | null } | null>(null);
  const saving = useRef(false);
  const { report } = useSettingPatch();
  const set = (key: keyof Draft) => (value: string) => setDraft((d) => ({ ...d, [key]: value }));
  const errorOf = (name: FieldName) => (refusal?.field === name ? refusal.sentence : null);

  const save = async (patch: Partial<RemoteSettings>) => {
    try {
      await remoteApi.save(patch);
    } catch (e) {
      // A mode needs the Gateway key, and the same click issues it (remote.md section 3.2): only for a save that lacks nothing else.
      if (view.key.issued || !NO_KEY.test(reason(e))) throw e;
      await remoteApi.issueKey();
      await remoteApi.save(patch);
    }
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (saving.current) return;
    saving.current = true;
    setRefusal(null);
    try {
      await save(patchOf(draft, address, view.settings.mode, typed));
      setTyped("");
      report("Saved");
    } catch (e) {
      setRefusal({ sentence: reason(e), field: fieldOf(reason(e), draft) });
      report("Not saved", true);
    } finally {
      saving.current = false;
      reload();
    }
  };

  const field = (name: FieldName & keyof Draft, label: string, hint?: string, number?: boolean) => (
    <FormField name={name} label={label} hint={hint} number={number} value={draft[name]} onChange={set(name)} error={errorOf(name)} />
  );

  return (
    <GroupCard title="How the phone reaches this machine" description="Nothing listens while the mode is off. A change cuts every phone off until the Gateway runs with it.">
      <form className="ui-form" noValidate onSubmit={(e) => void submit(e)}>
        <Row label="Mode" hint="lan: the phone is in your home network. vpn: it comes through a VPN you run. public: the port is open to the internet.">
          <Select aria-label="Mode" value={draft.mode} onChange={(e) => set("mode")(e.target.value)}>
            <option value="off">off</option>
            <option value="lan">lan</option>
            <option value="vpn">vpn</option>
            <option value="public">public</option>
          </Select>
        </Row>
        {draft.mode === "public" && (
          <div className="remote-public">
            {view.settings.mode !== "public" && (
              <p className="remote-warning" role="alert">
                {publicWarning(address, draft.port)}
              </p>
            )}
            <FormField
              name="publicAcknowledgement"
              label="Acknowledgement"
              hint={`${view.settings.mode === "public" ? "Leave it empty to keep what you typed. Otherwise type" : "Type"} this sentence exactly: ${ACKNOWLEDGEMENT}`}
              value={typed}
              onChange={setTyped}
              error={errorOf("publicAcknowledgement")}
            />
          </div>
        )}
        <div className="ui-form-grid">
          <AddressField mode={draft.mode} candidates={candidates} value={address} onChange={setAddress} error={errorOf("address")} />
          {field("port", "Port", "For the phone's connections.", true)}
          {field("advertise", "Address the phone connects to", "A name or an IP address. Empty: the address above.")}
          {field("pairingAddress", "Pairing address", "A private address. Empty: the address above in lan, none in vpn and public.")}
          {field("pairingPort", "Pairing port", "Open only while a pairing code is in force.", true)}
          {field("certFile", "Your certificate file", "An absolute path. Empty: the Gateway makes its own.")}
          {field("keyFile", "Your key file", "An absolute path, with the certificate file or not at all.")}
        </div>
        {refusal && refusal.field === null && (
          <p className="ui-inline-bad" data-error="form" role="alert">
            {refusal.sentence}
          </p>
        )}
        <div className="row">
          <button type="submit" className="primary">
            Save
          </button>
          {!view.key.issued && draft.mode !== "off" && <span className="hint">Saving also issues a Gateway key: a paired device can then connect again.</span>}
        </div>
      </form>
    </GroupCard>
  );
}
