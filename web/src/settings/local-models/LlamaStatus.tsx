// llama.cpp on its page (local-models.md sections 13 and 13.7): installed or not, what is missing, the router's state, port
// and failure, the program and KAgent's build.
import StatusCard from "../parts/StatusCard";
import { Badge, type BadgeTone } from "../ui";
import type { LlamaServer } from "./api";
import type { RouterState, RouterView } from "./library-api";

const ROUTER_STATE: Record<RouterState, { label: string; tone: BadgeTone }> = {
  notInstalled: { label: "Not installed", tone: "neutral" },
  stopped: { label: "Router stopped: it starts at the first local request", tone: "neutral" },
  starting: { label: "Router starting", tone: "accent" },
  running: { label: "Router running", tone: "ok" },
  failed: { label: "Router failed", tone: "bad" },
};

function RouterBadge({ router }: { router?: RouterView }) {
  if (!router) return null;
  const s = ROUTER_STATE[router.state] ?? { label: router.state, tone: "neutral" as BadgeTone };
  return <Badge tone={s.tone}>{router.state === "running" && router.port ? `${s.label} on port ${router.port}` : s.label}</Badge>;
}

export default function LlamaStatus({ llama, build }: { llama: LlamaServer; build: string | null }) {
  const missing = llama.missing.length > 0 ? `, ${llama.missing.length} options missing` : "";
  const facts = [
    ...(llama.path ? [{ label: "Program", value: <code>{llama.path}</code> }] : []),
    ...(build ? [{ label: "KAgent's build", value: <code>{build}</code> }] : []),
  ];
  return (
    <StatusCard title={llama.yours ? "KAgent's own llama-server" : "llama-server (llama.cpp)"} state={llama.installed ? { label: `Installed${missing}`, tone: "ok" } : { label: "Not installed", tone: "neutral" }} facts={facts}>
      {llama.installed ? (
        <p className="lm-router" data-router={llama.router?.state ?? "stopped"}>
          <RouterBadge router={llama.router} />
          {llama.router?.error && (
            <span className="lm-error" role="alert">
              {" "}
              {llama.router.error}
            </span>
          )}
        </p>
      ) : (
        <p className="hint lm-llama-missing" data-runtime="llama-server">
          {llama.hint}
        </p>
      )}
    </StatusCard>
  );
}
