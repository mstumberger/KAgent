// Intrusion detection on this PC: honeytokens, the persistence baseline and the report. The router and the LAN are in the Network view
// and Settings -> Network (ui-settings.md section 23).
import { useEffect, useState } from "react";
import { api } from "../api";
import { Page, PageHeader } from "../components/page/Page";
import { showView } from "../store";

interface SentinelState {
  honeytokens: { path: string; kind: string }[];
  baseline: boolean;
}
export default function Security() {
  const [sent, setSent] = useState<SentinelState | null>(null);
  const [msg, setMsg] = useState("");
  const [report, setReport] = useState("");

  const load = async () => {
    setSent(await api.get<SentinelState>("/api/sentinel"));
  };
  useEffect(() => {
    void load();
  }, []);

  const honey = async (enable: boolean) => {
    const r = await api.post<{ note?: string }>("/api/sentinel/honeytokens", { enable });
    setMsg(enable ? `Decoys created. ${r.note ?? ""}` : "Decoys removed.");
    void load();
  };
  const rebaseline = async () => {
    const r = await api.post<{ items: number }>("/api/sentinel/rebaseline");
    setMsg(`New persistence baseline: ${r.items} items. Changes from now on raise alerts.`);
    void load();
  };
  const runReport = async () => {
    setReport("running...");
    const r = await api.post<{ output: string }>("/api/ui/tools/security_report/call", { input: {} });
    setReport(r.output);
  };

  return (
    <Page>
      <PageHeader title="Security" />
      {msg && <pre className="banner">{msg}</pre>}
      <section className="card">
        <h3>Tripwires on this PC</h3>
        <p className="hint">
          Honeytokens are decoy credentials (~/.aws/credentials.legacy, ~/.ssh/id_backup, ~/.config/backup.env, ~/Documents/passwords-old.kdbx). Nothing legitimate opens them, so
          any access is a high alert.
        </p>
        <div className="row">
          {sent?.honeytokens.length ? (
            <>
              <span className="ok-text">{sent.honeytokens.length} decoys armed</span>
              <button onClick={() => void honey(false)}>Remove decoys</button>
            </>
          ) : (
            <button className="primary" onClick={() => void honey(true)}>
              Arm decoys
            </button>
          )}
        </div>
        <p className="hint">
          Persistence watch compares SSH keys, systemd units, autostart, cron, SUID programs, ld.so.preload, sudo/PAM and shell startup files against a baseline every 10 minutes.
          {sent?.baseline ? " Baseline exists." : " Baseline will be taken on the first run."}
        </p>
        <button onClick={() => void rebaseline()}>Accept current state as baseline</button>
        <button onClick={() => void runReport()}>Security report</button>
        {report && <pre className="tool-body">{report}</pre>}
      </section>

      <section className="card">
        <h3>Network</h3>
        <p className="hint">The router, the devices on your network, its threats and live connections moved to their own view. The router form is in Settings.</p>
        <div className="row">
          <button className="primary" onClick={() => showView("network")}>
            Open Network
          </button>
          <button onClick={() => showView("settings", "network")}>Router settings</button>
        </div>
      </section>
    </Page>
  );
}
