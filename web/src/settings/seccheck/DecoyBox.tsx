// The decoy paths of one watched server (security-checks.md section 19.8). The list is the owner's secret: everything that shows a path
// is marked data-private, so no snapshot of the page that a model can ask for holds it.
import { useState } from "react";
import { Confirm } from "../ui";
import type { Target } from "./api";
import CopyLine from "./CopyLine";

interface Props {
  target: Target;
  /** The feature is on. */
  enabled: boolean;
  busy: boolean;
  onMake: () => void;
  onRemove: () => void;
}

export default function DecoyBox({ target, enabled, busy, onMake, onRemove }: Props) {
  const [asking, setAsking] = useState<"replace" | "remove" | null>(null);
  const decoys = target.decoys;
  const behindProxy = !!target.signs?.behindProxy;
  const unread = !enabled ? "security checks are off" : target.proof.state !== "proven" ? "the ownership of this server is not proven" : "";
  return (
    <section className="sc-decoys" aria-label={`Decoy paths of ${target.label}`}>
      <h5>Decoy paths</h5>
      <p className="hint">
        Addresses that nothing links to and no honest visitor asks for. A request for one is a high alert at once. KAgent changes nothing on the server: you put the lines there yourself. Keep them to
        yourself. Switching off the watching of this server removes them.
      </p>
      {unread && <p className="hint">Nothing is being read right now, so a request raises no alert: {unread}.</p>}
      {!decoys ? (
        <div className="sc-actions">
          <button type="button" disabled={busy} onClick={onMake}>
            Make decoy paths
          </button>
        </div>
      ) : (
        <>
          <div data-private="">
            <p className="hint">
              Put these lines into the site's robots.txt. The file is public: a crawler that keeps its rules never asks for these addresses, and someone who reads it to find hidden things does.
            </p>
            <CopyLine label="Lines for robots.txt" text={decoys.robots.join("\n")} />
            <p className="hint">
              Optional, for nginx: answer each address with a plain notice. The notice is free and harmless, and it is not a protection. These lines are from documentation and were not tried on a
              server.
            </p>
            <CopyLine label="Lines for nginx" text={decoys.nginx.join("\n")} />
          </div>
          <p className="hint">
            To try it: the first look after switching on reads nothing, so wait until the logs were read once. Then ask for one of these addresses{behindProxy ? "" : " from an address that is not trusted"}.
            The alert comes at the next look (5 to 20 minutes).
          </p>
          {behindProxy && (
            <p className="hint">Behind a proxy the source is not known, so your trusted addresses alert too. One open alert covers every later touch until you acknowledge it.</p>
          )}
          <div className="sc-actions">
            <button type="button" disabled={busy} onClick={() => setAsking("replace")}>
              Make new ones
            </button>
            <button type="button" className="danger" disabled={busy} onClick={() => setAsking("remove")}>
              Remove decoy paths
            </button>
          </div>
        </>
      )}
      {asking && (
        <Confirm
          danger
          title={asking === "replace" ? "Make new decoy paths?" : "Remove the decoy paths?"}
          body="The old addresses stop raising alerts. Take their lines out of robots.txt and nginx on the server."
          confirmLabel={asking === "replace" ? "Make new ones" : "Remove"}
          onCancel={() => setAsking(null)}
          onConfirm={() => {
            const what = asking;
            setAsking(null);
            if (what === "replace") onMake();
            else onRemove();
          }}
        />
      )}
    </section>
  );
}
