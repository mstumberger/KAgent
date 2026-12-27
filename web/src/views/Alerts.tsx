// Alerts raised by the watchers, sentinel and network monitor.
import { useEffect, useState } from "react";
import { api, type Alert } from "../api";
import { openSession, refreshSessions, refreshState, setView, useStore } from "../store";
import AckAllAlerts from "../components/AckAllAlerts";
import { Page, PageHeader } from "../components/page/Page";
import Markets from "./markets/Markets";
import "./markets/markets.css";
import { countRender } from "../perfCount";

export default function Alerts() {
  const s = useStore();
  countRender("Alerts");
  const [alerts, setAlerts] = useState<Alert[]>([]);
  const [all, setAll] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [tab, setTab] = useState<"alerts" | "markets">("alerts");

  const load = async () => {
    const now = await api.get<Alert[]>(`/api/alerts?limit=200${all ? "" : "&status=open"}`);
    setAlerts(now);
    return now;
  };
  useEffect(() => {
    void load();
  }, [all, s.alertsTick]);

  const acked = (ids: string[]) => {
    setAlerts((a) => (all ? a.map((x) => (ids.includes(x.id) ? { ...x, status: "acked" } : x)) : a.filter((x) => !ids.includes(x.id))));
    void refreshState();
  };
  const ack = async (id: string) => {
    await api.post(`/api/alerts/${id}/ack`, {});
    acked([id]);
  };
  const investigate = async (id: string) => {
    setBusy(id);
    const r = await api.post<{ sessionId: string }>(`/api/alerts/${id}/investigate`);
    await refreshSessions();
    await openSession(r.sessionId);
    setView("chat");
  };

  return (
    <Page>
      <PageHeader
        title="Alerts"
        actions={
          tab === "alerts" ? (
            <>
              <AckAllAlerts shown={alerts} onAcked={acked} reload={load} />
              <label className="inline">
                <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} /> show acknowledged
              </label>
            </>
          ) : undefined
        }
      />
      <div className="mk-tabs" role="tablist" aria-label="Alerts">
        {(
          [
            ["alerts", "Alerts"],
            ["markets", "Markets"],
          ] as const
        ).map(([id, label]) => (
          <button key={id} role="tab" aria-selected={tab === id} data-tab={id} onClick={() => setTab(id)}>
            {label}
          </button>
        ))}
      </div>
      {tab === "markets" && <Markets />}
      {tab === "alerts" && alerts.length === 0 && <div className="empty">No {all ? "" : "open "}alerts. KAgent watches the journal, services, disks, temperatures, SSH, persistence and (if configured) your router.</div>}
      {tab === "alerts" && alerts.map((a) => (
        <div key={a.id} className={`alert-card sev-${a.severity} st-${a.status}`}>
          <div className="alert-head">
            <span className={`sev sev-${a.severity}`}>{a.severity}</span>
            <span className="alert-title">{a.title}</span>
            {a.count > 1 && <span className="count">x{a.count}</span>}
            <span className="spacer" />
            <span className="ts">{new Date(a.lastSeen).toLocaleString()}</span>
          </div>
          <div className="alert-cause">{a.cause}</div>
          {a.evidence?.[0]?.text && <pre className="alert-evidence">{a.evidence.map((e) => e.text).join("\n")}</pre>}
          <div className="alert-proposal">Suggested: {a.proposal}</div>
          <div className="alert-actions">
            <button className="primary" disabled={busy === a.id} onClick={() => void investigate(a.id)}>
              Investigate
            </button>
            {a.status === "open" && <button onClick={() => void ack(a.id)}>Acknowledge</button>}
            <span className="rule">{a.rule}</span>
            {a.status === "acked" && a.ackedBy && <span className="ts">acknowledged {a.ackedBy.by === "agent" ? "by KAgent, as you asked" : a.ackedBy.by === "telegram" ? "from Telegram" : "by you"}</span>}
          </div>
        </div>
      ))}
    </Page>
  );
}
