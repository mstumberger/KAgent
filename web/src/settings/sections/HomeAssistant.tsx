// Settings -> Home Assistant (home-assistant.md section 9): the address, the switch, the cap, the token (set or cleared here, never shown),
// and Test connection. The one place the integration can be switched on.
import { useEffect, useState } from "react";
import { api } from "../../api";
import { events } from "../../events";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { Field, GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";

interface HomeView {
  enabled: boolean;
  url: string;
  maxEntities: number;
  hasToken: boolean;
  tokenFor: string;
}

interface TestResult {
  ok: boolean;
  message: string;
  version?: string;
  location?: string;
  entities?: number;
}

const fail = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function HomeAssistant({ title, description }: SectionProps) {
  const cfg = useStore().state?.settings?.home ?? {};
  const { save } = useSettingPatch();
  const [view, setView] = useState<HomeView | null>(null);
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [url, setUrl, urlDirty] = useDraft<string>(cfg.url ?? "");
  const [max, setMax, maxDirty] = useDraft<number>(cfg.maxEntities ?? 20);
  const load = () => {
    api.get<HomeView>("/api/home-assistant").then(setView, () => setView(null));
  };
  useEffect(() => {
    load();
    return events.on((ev) => {
      if (ev.type === "settingsChanged") load();
    });
  }, []);
  const run = (what: Promise<unknown>, after?: (v: unknown) => void) => {
    setBusy(true);
    setNote(null);
    what.then(
      (v) => {
        setBusy(false);
        after?.(v);
        load();
      },
      (e) => {
        setBusy(false);
        setNote({ ok: false, text: fail(e) });
      },
    );
  };
  const on = cfg.enabled ?? false;
  const stored = view?.hasToken ?? false;
  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Home Assistant" description="Your own Home Assistant, so you can see and control the devices of your home from a chat or by voice. Off until you switch it on, here.">
        <Field label="Address" hint="The server alone, like http://homeassistant.local:8123. Plain http only for this computer or your home network; anywhere else https.">
          <input aria-label="Home Assistant address" data-testid="home-url" value={url} spellCheck={false} placeholder="http://homeassistant.local:8123" onChange={(e) => setUrl(e.target.value)} />
        </Field>
        <Row label="Devices in one action" hint="At most this many devices change in one action, so a long list is always on the card you answer (1 to 100).">
          <input aria-label="Devices in one action" data-testid="home-max" type="number" min={1} max={100} value={max} onChange={(e) => setMax(Number(e.target.value))} />
        </Row>
        <div className="row">
          <button className="primary" data-testid="home-save" disabled={(!urlDirty && !maxDirty) || busy} onClick={() => run(save("home", { url: url.trim(), maxEntities: max }))}>
            Save
          </button>
        </div>
        <Field
          label="Long-lived access token"
          hint={stored ? "A token is stored for this address. Enter a new one to replace it." : view?.tokenFor ? `A token is stored for ${view.tokenFor}, not for this address: it is not sent here.` : "Make one in your Home Assistant profile, under Security. Prefer a user of its own without admin rights."}
        >
          <input aria-label="Home Assistant token" data-testid="home-token" type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} />
        </Field>
        <div className="row">
          <button
            className="primary"
            data-testid="home-set-token"
            disabled={!token.trim() || busy}
            onClick={() => {
              const t = token;
              setToken("");
              run(api.put("/api/home-assistant/token", { token: t }));
            }}
          >
            Set token
          </button>
          <button data-testid="home-clear-token" disabled={!stored || busy} onClick={() => run(api.del("/api/home-assistant/token"))}>
            Clear token
          </button>
          <button
            data-testid="home-test"
            disabled={busy || !stored}
            title="Asks Home Assistant for its version and its list of devices, and changes nothing"
            onClick={() => run(api.post<TestResult>("/api/home-assistant/test"), (v) => setNote({ ok: (v as TestResult).ok, text: (v as TestResult).message }))}
          >
            Test connection
          </button>
        </div>
        {note && (
          <p className={note.ok ? "hint" : "ui-inline-bad"} data-testid="home-test-result" role={note.ok ? undefined : "alert"}>
            {note.text}
          </p>
        )}
        <Row label="Use Home Assistant" hint="The home tool for chat and voice: list devices, read their state, and run a fixed set of actions.">
          <Toggle title="Use Home Assistant" checked={on} disabled={!cfg.url} onChange={(enabled) => run(save("home", { enabled }))} />
        </Row>
        <ul className="hint" data-testid="home-boundary">
          <li>Every action asks like any change, and says which device by its name and id.</li>
          <li>Locks, the alarm, garage doors, doors, gates, valves, sirens, scenes and scripts ask every time, in every mode, and never run from a schedule, a workflow, a subagent or Telegram.</li>
          <li>No lock or alarm code is ever stored or sent: a device that needs one is done in Home Assistant itself.</li>
          <li>After every action KAgent reads the device again and tells you what it really is.</li>
        </ul>
      </GroupCard>
    </SectionPage>
  );
}
