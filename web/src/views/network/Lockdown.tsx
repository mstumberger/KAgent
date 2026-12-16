// The Lockdown card (network-guard.md sections 22.5 and 22.6): the owner's emergency cut of the whole house from the internet, for 5 to 60
// minutes, ended by the router itself. The red button opens the confirm sheet (the page owns it); the countdown runs from the router's own
// remaining time, so it is right after a restart of KAgent too. End now is one click: ending only lowers the risk.
import { useEffect, useState } from "react";
import { ApiError } from "../../api";
import Select from "../../settings/Select";
import type { Act } from "./actions";
import { hours } from "./actions";
import { Card, Stat, type RouterState } from "./Cards";
import { clockLeft, guard, type LockHalf, type LockStatus } from "./guardApi";

const say = (e: unknown) => (e instanceof ApiError ? e.message : String(e));
const CHOICES = [5, 10, 15, 30, 60];

/** Seconds left now, from the router's answer and when it was read. */
function useLeft(s: LockStatus | null, readAt: number): number | null {
  const [now, setNow] = useState(() => Date.now());
  const counting = !!s?.active && s.secondsLeft !== null;
  useEffect(() => {
    if (!counting) return;
    const t = window.setInterval(() => {
      setNow(Date.now());
    }, 1000);
    return () => {
      window.clearInterval(t);
    };
  }, [counting]);
  if (!s?.active || s.secondsLeft === null) return null;
  return Math.max(0, s.secondsLeft - (now - readAt) / 1000);
}

type Cut = "all" | "ipv4" | "ipv6" | "none";

const HEADLINE: Record<Cut | "unknown", string> = {
  all: "The house is off the internet.",
  ipv4: "The house is off the internet over IPv4 only.",
  ipv6: "The house is off the internet over IPv6 only.",
  none: "A lockdown entry is on, but the house is not cut off.",
  unknown: "A lockdown is on; what it cuts cannot be read now.",
};

/** What is cut, as the daemon says; an older daemon sends no `cut`, and then only its IPv6 half is told apart. */
function cutOf(status: LockStatus | null): Cut | null {
  if (!status) return null;
  if (status.cut !== undefined) return status.cut;
  return !status.ipv6 || status.ipv6.active ? "all" : "ipv4";
}

/** Why one half is not cut. */
function notCut(h: LockHalf | undefined, name: string): string {
  if (h?.rule === false) return `the router has no enabled ${name} lockdown rule`;
  if (h && !h.active) return `the ${name} entry is not on`;
  return `the ${name} half cannot be read`;
}

export default function Lockdown({ status, readAt, state, onAct, reload }: { status: LockStatus | null; readAt: number; state: RouterState; onAct: (a: Act) => void; reload: () => void }) {
  const [minutes, setMinutes] = useState(10);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState("");
  const left = useLeft(status, readAt);
  const cut = cutOf(status);
  const end = async () => {
    setBusy(true);
    setMsg("");
    try {
      await guard.endLockdown();
      reload();
    } catch (e) {
      setMsg(say(e));
    } finally {
      setBusy(false);
    }
  };
  const why = !status
    ? ""
    : !status.routerOk
      ? "The router does not answer, so a lockdown cannot be made or checked now."
      : !status.blockingEnabled
        ? "Blocking is off: allow it on the Blocking card first."
        : status.rule === false
          ? "The router has no lockdown rule (kagent:lockdown), so a lockdown would cut nothing. Paste the lockdown line of the setup first."
          : "";
  return (
    <Card id="lockdown" title="Lockdown" hint="An emergency cut: every device of the house loses the internet for a few minutes, and the router ends it by itself. The network inside the house, the router and this window keep working.">
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so the house cannot be locked down.</p>}
      {state === "down" && <p className="net-state warn" data-state="unreachable">The router does not answer, so a lockdown cannot be made or ended now.</p>}
      {state !== "unset" && status && (
        <>
          {status.active ? (
            <div className="net-state bad net-lock" data-state="locked" role="status">
              <b data-cut={cut ?? "unknown"}>{HEADLINE[cut ?? "unknown"]}</b>{" "}
              <span data-countdown>{left === null ? "The time left is not known now." : `${clockLeft(left)} left, then the router ends it by itself.`}</span>
              {cut === "ipv4" && (
                <div className="hint" data-state="ipv6-not-cut">
                  IPv6 traffic is not cut: {notCut(status.ipv6, "IPv6")}, so a device that reaches the internet over IPv6 keeps it.
                </div>
              )}
              {cut === "ipv6" && (
                <div className="hint" data-state="ipv4-not-cut">
                  IPv4 traffic is not cut: {notCut(status.ipv4, "IPv4")}, so almost every device keeps the internet. End now and lock down again.
                </div>
              )}
              {cut === "none" && (
                <div className="hint" data-state="nothing-cut">
                  The lockdown entry is on, but no half has its rule on the router (missing or disabled), so nothing is cut. Paste the lockdown lines of the setup.
                </div>
              )}
              {status.madeByKAgent === false ? (
                <div className="hint">This entry was not made by KAgent: remove it on the router.</div>
              ) : (
                <div className="row">
                  <button className="primary" data-act="lockdown-end" disabled={busy} onClick={() => void end()}>{busy ? "Ending..." : "End now"}</button>
                </div>
              )}
            </div>
          ) : (
            <div className="row net-row">
              <Select value={minutes} onChange={(e) => setMinutes(Number(e.target.value))} aria-label="Lockdown minutes" disabled={!!why}>
                {CHOICES.map((m) => (
                  <option key={m} value={m}>{hours(m)}</option>
                ))}
              </Select>
              <button className="danger" data-act="lockdown" disabled={!!why || state !== "up"} onClick={() => onAct({ kind: "lockdown", minutes })}>Lock down the house</button>
            </div>
          )}
          {why && !status.active && <p className="net-state warn" data-state="lockdown-refused">{why}</p>}
          <div className="net-stats">
            <Stat label="Lockdown rule on the router" tone={status.rule ? "ok" : status.rule === false ? "warn" : undefined}>{status.rule === null ? "not read" : status.rule ? "found" : "missing: a lockdown would cut nothing"}</Stat>
            {status.ipv6 && (
              <Stat label="IPv6 lockdown rule" tone={status.ipv6.rule ? "ok" : status.ipv6.rule === false ? "warn" : undefined}>
                {status.ipv6.rule == null ? "not read" : status.ipv6.rule ? "found" : "missing: IPv6 would not be cut"}
              </Stat>
            )}
          </div>
        </>
      )}
      {state !== "unset" && !status && <p className="hint">Reading...</p>}
      {msg && <p className="net-state bad" role="alert" data-state="failed">{msg}</p>}
    </Card>
  );
}
