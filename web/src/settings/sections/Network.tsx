// Settings -> Network (ui-settings.md section 23): the router KAgent reads. It was a card of Security. The password field is write-only:
// the daemon never sends it back, and the field is empty again after a save.
import { useEffect, useRef, useState } from "react";
import "../../views/network/network.css";
import { ApiError } from "../../api";
import { EMPTY_CFG, readRouter, saveRouter, type NetState, type RouterCfg } from "../../views/network/routerApi";
import type { SectionProps } from "../registry";
import { Field, GroupCard, SectionPage, Toggle } from "../ui";
import NetworkSpoken from "./NetworkSpoken";

export default function NetworkSection({ title, description }: SectionProps) {
  const [net, setNet] = useState<NetState | null>(null);
  const [cfg, setCfg] = useState<RouterCfg>(EMPTY_CFG);
  const [password, setPassword] = useState("");
  const [msg, setMsg] = useState<{ text: string; bad: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const alive = useRef(true);

  const load = async () => {
    try {
      const n = await readRouter();
      if (!alive.current) return;
      setNet(n);
      if (n.configured) setCfg({ ...EMPTY_CFG, ...n.config });
    } catch (e) {
      if (alive.current) setMsg({ text: e instanceof ApiError ? e.message : String(e), bad: true });
    }
  };
  useEffect(() => {
    alive.current = true;
    void load();
    return () => {
      alive.current = false;
    };
  }, []);

  const save = async () => {
    setBusy(true);
    setMsg({ text: "Connecting to the router...", bad: false });
    try {
      const r = await saveRouter(cfg, password);
      if (!alive.current) return;
      setPassword("");
      setCfg({ ...EMPTY_CFG, ...r.config });
      setMsg(r.router.ok ? { text: "Router connected; certificate pinned.", bad: false } : { text: `Saved, but the router did not answer: ${r.router.error ?? "no answer"}`, bad: true });
      void load();
    } catch (e) {
      if (alive.current) setMsg({ text: `Not saved: ${e instanceof ApiError ? e.message : String(e)}`, bad: true });
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  const set = <K extends keyof RouterCfg>(k: K, v: RouterCfg[K]) => setCfg((c) => ({ ...c, [k]: v }));
  const live = net?.router;
  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="MikroTik router">
        <p className="hint net-intro">A read-only REST user and Traffic Flow (IPFIX) to this PC. Run kagentd mikrotik-setup &lt;this-PC-IP&gt; for the RouterOS commands.</p>
        <div className="net-form">
          <Field label="Router host">
            <input value={cfg.host} placeholder="192.168.88.1" onChange={(e) => set("host", e.target.value)} />
          </Field>
          <Field label="User">
            <input value={cfg.user} onChange={(e) => set("user", e.target.value)} />
          </Field>
          <Field label="Password" hint={net?.configured ? "Saved. Leave empty to keep it; it is never shown again." : "Kept in KAgent's secret file, never shown again."}>
            <input type="password" autoComplete="new-password" value={password} placeholder={net?.configured ? "(unchanged)" : ""} onChange={(e) => setPassword(e.target.value)} />
          </Field>
          <Field label="Flow port">
            <input type="number" value={cfg.flowPort} onChange={(e) => set("flowPort", Number(e.target.value))} />
          </Field>
          <Field label="Honeypot IP">
            <input value={cfg.honeypotIp} placeholder="optional" onChange={(e) => set("honeypotIp", e.target.value)} />
          </Field>
          <Field label="Trap user">
            <input value={cfg.trapUser} placeholder="admin2" onChange={(e) => set("trapUser", e.target.value)} />
          </Field>
        </div>
        <Toggle checked={cfg.https} onChange={(v) => set("https", v)} label="HTTPS (pinned certificate)" />
        {cfg.fingerprint && <p className="hint net-pin">Pinned: {cfg.fingerprint}</p>}
        <div className="row net-save">
          <button className="primary" disabled={!cfg.host || busy} onClick={() => void save()}>
            Save and connect
          </button>
          {msg && (
            <span className={msg.bad ? "ui-inline-bad" : "ok-text"} role="status">
              {msg.text}
            </span>
          )}
        </div>
        {net?.configured && live && (
          <p className={live.ok ? "ok-text" : "bad-text"} data-testid="router-state">
            {live.ok ? `Connected: ${String(live.resource?.["board-name"] ?? "")} RouterOS ${String(live.resource?.version ?? "")}` : `Not reachable: ${live.error ?? "no answer"}`}
          </p>
        )}
      </GroupCard>
      <NetworkSpoken />
    </SectionPage>
  );
}
