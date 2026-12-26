// A local engine of the Speech card (local-speech.md section 8): whisper.cpp or Piper, a program the owner installs and KAgent runs. The
// program's path, the model or voice from the fixed list, and Install with the licences FIRST (the tick is checked by the daemon too),
// then what is downloaded, progress, and Remove. KAgent downloads no program: neither project publishes a Linux program.
import { useCallback, useEffect, useState } from "react";
import Select from "../Select";
import { Badge, Row } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { speechApi, type LocalChoice, type LocalEngine as Engine, type LocalView, type SpeechKind, type SpeechPick, type VoiceProvider } from "./api";
import { InOldFolder } from "../local-models/InOldFolder";

const NO_PROGRAM = "KAgent does not download programs: neither project publishes a Linux program to download.";

const FORGET_NOTE =
  "Leave it off: a later Install must bring the same file as the first time. Tick it only to accept a new version of the file from its project; the next Install then records the new file.";

const mb = (bytes: number) => `${Math.ceil(bytes / (1024 * 1024))} MB`;

/** A text field saved when it is left or Enter is pressed (keyed by its saved value). */
function PathField({ label, value, placeholder, onSave }: { label: string; value: string; placeholder: string; onSave: (v: string) => void }) {
  const [text, setText] = useState(value);
  const commit = () => {
    if (text.trim() !== value) onSave(text.trim());
  };
  return <input aria-label={label} value={text} placeholder={placeholder} onChange={(e) => setText(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && commit()} />;
}

function Licences({ engine, choice }: { engine: Engine; choice: LocalChoice }) {
  return (
    <div className="sp-licences" aria-label="Licences">
      <strong>Licences</strong>
      {[
        { what: `${engine.name} (the program you install)`, l: engine.licence },
        { what: choice.id, l: choice.licence },
      ].map(({ what, l }) => (
        <p key={what} className="sp-licence">
          <span>{`${what}: `}</span>
          <a href={l.url} target="_blank" rel="noreferrer">
            {l.name}
          </a>
          <span className="hint">{` ${l.summary}`}</span>
        </p>
      ))}
    </div>
  );
}

function InstallPanel({ engine, choice, note, busy, onInstall }: { engine: Engine; choice: LocalChoice; note: string; busy: boolean; onInstall: () => void }) {
  const [read, setRead] = useState(false);
  return (
    <div className="sp-install" aria-label={`Install ${choice.id}`}>
      <Licences engine={engine} choice={choice} />
      <label className="sp-tick">
        <input type="checkbox" checked={read} onChange={(e) => setRead(e.target.checked)} /> I have read the licences
      </label>
      <div className="sp-files" aria-label="What will be downloaded">
        <strong>What will be downloaded</strong>
        <ul>
          {choice.files.map((f) => (
            <li key={f.name}>
              <code>{f.name}</code>
              {` about ${f.documented} (at most ${mb(f.maxBytes)}), from ${f.host}`}
              {f.replaces && <strong className="warn-text">{" - replaces the file that is there"}</strong>}
            </li>
          ))}
        </ul>
        {choice.files.some((f) => !f.sha256) && <span className="hint">{note}</span>}
      </div>
      <button className="primary" disabled={!read || busy} onClick={onInstall}>
        {`Install ${choice.id}`}
      </button>
    </div>
  );
}

export default function LocalEngine({ p, kind, pick, reload }: { p: VoiceProvider; kind: SpeechKind; pick: SpeechPick; reload: () => void }) {
  const { save } = useSettingPatch();
  const [view, setView] = useState<LocalView | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [forget, setForget] = useState(false);
  const load = useCallback(() => {
    void speechApi
      .local()
      .then(setView)
      .catch((e) => setError(e instanceof Error ? e.message : String(e)));
  }, []);
  useEffect(() => {
    load();
  }, [load, pick.model, pick.voice]);
  const engine = view?.engines.find((e) => e.provider === p.id);
  const downloading = !!engine?.choices.some((c) => c.state === "downloading");
  // While something comes down, look again every second; stop when nothing does.
  useEffect(() => {
    if (!downloading) return undefined;
    const t = window.setInterval(load, 1000);
    return () => {
      window.clearInterval(t);
    };
  }, [downloading, load]);
  if (!view || !engine) return error ? <p className="ui-inline-bad">{error}</p> : null;
  const field = engine.id === "whisper" ? "whisperProgram" : "piperProgram";
  const setting = kind === "stt" ? "sttModel" : "ttsVoice";
  const chosen = (kind === "stt" ? pick.model : pick.voice) || engine.choices[0]?.id;
  const choice = engine.choices.find((c) => c.id === chosen) ?? engine.choices[0];
  const act = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setError("");
    try {
      await f();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
      load();
      reload();
    }
  };
  const programRow = (
    <>
      <Row label="Program" hint={engine.id === "whisper" ? "The absolute path of whisper-cli." : "The absolute path of the python3 of an environment where piper-tts is installed."} stacked>
        <PathField key={engine.program.path} label={`${engine.name} program`} value={engine.program.path} placeholder={engine.id === "whisper" ? "/usr/bin/whisper-cli" : "/home/you/piper-env/bin/python3"} onSave={(v) => void save("voice", { [field]: v })} />
        {engine.program.path ? (
          engine.program.ok ? <Badge tone="ok">{`Found: ${engine.program.path}`}</Badge> : <span className="ui-inline-bad">{engine.program.why}</span>
        ) : (
          <span className="hint">
            {"Install it with your package manager or the project's instructions, then type its path here. "}
            <a href={engine.projectUrl} target="_blank" rel="noreferrer">
              Project page
            </a>
          </span>
        )}
        <span className="hint">{NO_PROGRAM}</span>
        <span className="hint">{engine.program.install}</span>
      </Row>
      <Row label={engine.id === "whisper" ? "Model" : "Voice"}>
        <Select aria-label={`${engine.name} ${engine.id === "whisper" ? "model" : "voice"}`} value={choice.id} onChange={(e) => void save("voice", { [setting]: e.target.value })}>
          {engine.choices.map((c) => (
            <option key={c.id} value={c.id}>
              {`${c.id} (${c.installed ? "installed" : "not installed"})`}
            </option>
          ))}
        </Select>
      </Row>
    </>
  );
  const removeBlock = (
    <>
      <button disabled={busy} onClick={() => void act(() => speechApi.remove(engine.id, choice.id, forget)).then(() => setForget(false))}>
        {`Remove ${choice.id}`}
      </button>
      <span className="hint">{`Deletes the files KAgent downloaded for ${choice.id}, nothing else.`}</span>
      <label className="sp-tick">
        <input type="checkbox" aria-label="Also forget the recorded fingerprint" checked={forget} onChange={(e) => setForget(e.target.checked)} /> Also forget the recorded fingerprint
      </label>
      <span className="hint">{FORGET_NOTE}</span>
    </>
  );
  return (
    <div className="sp-local" data-engine={engine.id}>
      {programRow}
      {choice.state === "installed" ? (
        <div className="sp-installed">
          <Badge tone="ok">{`${choice.id} is installed`}</Badge>
          {removeBlock}
        </div>
      ) : choice.state === "downloading" ? (
        <div className="sp-progress" role="status">
          <progress max={1} value={choice.progress ?? 0} />
          <span>{`Downloading ${choice.id}: ${Math.round((choice.progress ?? 0) * 100)} %`}</span>
        </div>
      ) : (
        <>
          {choice.state === "failed" && (
            <p className="ui-inline-bad" role="alert">
              {`The download of ${choice.id} failed: ${choice.error ?? "no reason given"}. Nothing of it was kept.`}
            </p>
          )}
          {choice.inOldFolder ? (
            <InOldFolder what={choice.id} from={choice.inOldFolder} />
          ) : (
            <InstallPanel key={choice.id} engine={engine} choice={choice} note={view.checksumNote} busy={busy} onInstall={() => void act(() => speechApi.install(engine.id, choice.id, true))} />
          )}
          {choice.fingerprint && <div className="sp-forget">{removeBlock}</div>}
        </>
      )}
      <span className={view.sandbox.ok ? "hint" : "hint warn-text"}>{view.sandbox.ok ? "Runs in the sandbox: no network, read-only except its own folder." : view.sandbox.why}</span>
      {error && (
        <p className="ui-inline-bad" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
