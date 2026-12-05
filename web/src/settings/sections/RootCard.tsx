// The Root card (priv-ops.md sections 6 to 8, api.md section 29): the root helper as it is installed, compared with
// this KAgent, its operations, the root shell's switch, and the commands the owner runs as root. KAgent never runs them.
import { useEffect, useState } from "react";
import { api } from "../../api";
import { Badge, GroupCard, Row } from "../ui";
import "../../components/root.css";

export interface RootView {
  helper: string;
  privilege: string;
  info: { api: number; version: string; ops: string[]; rootShell: boolean } | null;
  expectedApi: number;
  daemonVersion: string;
  older: boolean;
  rootShell: "on" | "off" | "unknown";
  note: string;
  commands: { reinstall: string[]; enable: string[]; disable: string[] };
}

/** Commands to paste into a terminal, with a Copy button. */
function Commands({ label, lines }: { label: string; lines: string[] }) {
  const [copied, setCopied] = useState(false);
  const text = lines.join("\n");
  return (
    <div className="root-commands">
      <div className="root-commands-head">
        <span>{label}</span>
        <button
          aria-label={`Copy: ${label}`}
          onClick={() =>
            void navigator.clipboard?.writeText(text).then(
              () => setCopied(true),
              () => setCopied(false),
            )
          }
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre className="root-commands-text">{text}</pre>
    </div>
  );
}

export default function RootCard() {
  const [view, setView] = useState<RootView | null>(null);
  const [error, setError] = useState("");
  const load = () => {
    api.get<RootView>("/api/root").then(
      (v) => {
        setView(v);
        setError("");
      },
      (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
    );
  };
  useEffect(() => {
    load();
  }, []);
  const installed = view?.helper === "installed";
  return (
    <GroupCard title="Root" description="What runs as root, and how. System updates and the root shell go through the root helper; each one asks you every time.">
      {error && <p className="hint">Could not read the helper's state: {error}</p>}
      {view && (
        <>
          <Row label="Root helper">
            <Badge tone={installed ? (view.older ? "warn" : "ok") : "bad"}>{view.helper}</Badge>
          </Row>
          <Row label="Version" hint={`This KAgent needs helper API ${view.expectedApi}.`}>
            <span className="root-version">{view.info ? `helper ${view.info.version}, API ${view.info.api}` : "not known"} / KAgent {view.daemonVersion}</span>
          </Row>
          {view.older && <p className="hint root-older">The installed helper is older than this KAgent: reinstall it with the commands below.</p>}
          {view.note && !view.older && <p className="hint">{view.note}</p>}
          {view.info && (
            <Row label="Operations" stacked>
              <span className="root-ops">{view.info.ops.join(", ")}</span>
            </Row>
          )}
          <Row label="Root shell" hint="The shell tool's sudo option. Once on, any command you confirm runs as root: your confirmation is the only guard.">
            <Badge tone={view.rootShell === "on" ? "warn" : view.rootShell === "off" ? "neutral" : "bad"}>{view.rootShell}</Badge>
          </Row>
          <p className="hint">Run these yourself in a terminal; KAgent never runs them.</p>
          {(!installed || view.older) && <Commands label="Install or reinstall the helper" lines={view.commands.reinstall} />}
          {view.rootShell !== "on" && <Commands label="Switch the root shell on" lines={view.commands.enable} />}
          {view.rootShell !== "off" && <Commands label="Switch the root shell off" lines={view.commands.disable} />}
          <div className="row">
            <button onClick={load}>Check again</button>
          </div>
        </>
      )}
    </GroupCard>
  );
}
