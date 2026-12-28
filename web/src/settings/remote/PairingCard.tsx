// Pairing (remote.md section 7): the click that makes a code, its QR code with the time left, and Stop. The code lives in this card only
// and is drawn only while the daemon's view names it; when it ends the card says how. Leaving the page (another section or view, a
// close or a reload) ends the code this card made (section 7.6); a window that only loses the focus ends nothing.
import { useEffect, useRef, useState } from "react";
import { sendOnExit } from "../../api";
import { GroupCard } from "../ui";
import { reason, remoteApi, type PairingCode, type RemoteView } from "./api";
import QrCode from "./QrCode";

interface Made extends PairingCode {
  /** The first read of the view that was asked for after the code was made. */
  seq: number;
  /** The devices there were before. */
  known: string[];
}

const LOCKED = "Pairing was stopped after 5 wrong codes. Make a new code.";

/** End the code without waiting for an answer: the page is going away. */
const endOnLeave = () => sendOnExit("DELETE", "/api/remote/pairing-code");

/** How a code that is no longer drawn ended. */
function ending(made: Made, view: RemoteView, stopped: boolean, seconds: number): string {
  const paired = view.devices.find((d) => !made.known.includes(d.id));
  if (paired) return `The code was used: ${paired.name} was paired.`;
  if (view.pairingStopped) return LOCKED;
  if (stopped) return "You stopped pairing. The code no longer works.";
  // The Gateway counts the same two minutes, and its word may come a moment before the last second here is over.
  if (seconds <= 1) return "The code expired. Make a new one.";
  return `The code ended before it was used${view.gateway.state === "running" ? "" : ": the Gateway is not connected"}. Make a new one.`;
}

/** The fingerprint in groups of four, for comparing by eye. */
const grouped = (text: string) => text.match(/.{1,4}/g)?.join(" ") ?? "";

export default function PairingCard({ view, seq, reload }: { view: RemoteView; seq: number; reload: () => number }) {
  const [made, setMade] = useState<Made | null>(null);
  const [stopped, setStopped] = useState(false);
  const [making, setMaking] = useState(false);
  // A sentence of the daemon holds for the state it was said in: a change of the mode or of the Gateway takes it away.
  const [said, setSaid] = useState<{ text: string; of: string } | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const state = `${view.settings.mode} ${view.gateway.state}`;
  const error = said?.of === state ? said.text : null;
  const setError = (text: string | null) => setSaid(text === null ? null : { text, of: state });
  const busy = useRef(false);
  const pair = useRef<HTMLButtonElement>(null);

  const seconds = made ? Math.max(0, Math.ceil((new Date(made.expiresAt).getTime() - now) / 1000)) : 0;
  const replaced = made !== null && seq >= made.seq && view.pairing?.expiresAt !== made.expiresAt;
  const live = made !== null && !stopped && !replaced && seconds > 0;
  // A code this card does not draw: made before the page was opened again, or in another window.
  const elsewhere = !live && !making && view.pairing !== null && view.pairing.expiresAt !== made?.expiresAt;

  // Whether a code this card made is in force now: what leaving the page has to end. A code of another window is not this card's.
  const mine = useRef(false);
  const here = useRef(true);
  useEffect(() => {
    mine.current = live;
  }, [live]);

  useEffect(() => {
    here.current = true;
    const leave = () => {
      if (!mine.current) return;
      mine.current = false;
      endOnLeave();
    };
    window.addEventListener("pagehide", leave);
    return () => {
      window.removeEventListener("pagehide", leave);
      here.current = false;
      leave();
    };
  }, []);

  useEffect(() => {
    if (!live) return;
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => {
      clearInterval(timer);
    };
  }, [live]);

  const make = async () => {
    if (busy.current) return;
    busy.current = true;
    setMaking(true);
    setError(null);
    try {
      const code = await remoteApi.pairingCode();
      // The page was left while the code was being made: it is drawn nowhere, so it ends now.
      if (!here.current) {
        endOnLeave();
        return;
      }
      setStopped(false);
      setNow(Date.now());
      setMade({ ...code, seq: reload(), known: view.devices.map((d) => d.id) });
    } catch (e) {
      setError(reason(e));
      reload();
    } finally {
      busy.current = false;
      setMaking(false);
    }
  };

  const stop = async () => {
    setStopped(true);
    mine.current = false;
    setError(null);
    pair.current?.focus();
    try {
      await remoteApi.stopPairing();
    } catch (e) {
      setError(`The code may still be in force: ${reason(e)}`);
    }
    reload();
  };

  const over = made !== null && !live && !making ? ending(made, view, stopped, seconds) : view.pairingStopped && made === null ? LOCKED : null;

  return (
    <GroupCard title="Pair a phone" description="A code works once, for two minutes. The phone scans it in your home network. It is shown as a QR code only.">
      <div className="row">
        <button ref={pair} type="button" className="primary" onClick={() => void make()}>
          Pair a phone
        </button>
        {(live || elsewhere) && (
          <button type="button" onClick={() => void stop()}>
            Stop
          </button>
        )}
      </div>
      {error && (
        <p className="ui-inline-bad" data-error="pairing" role="alert">
          {error}
        </p>
      )}
      {live && made && (
        <div className="remote-pairing">
          <QrCode qr={made.qr} />
          <p className="remote-left">
            {seconds} second{seconds === 1 ? "" : "s"} left
          </p>
          {view.gateway.fingerprint && (
            <p className="remote-compare">
              Certificate fingerprint, to compare with the phone: <code className="remote-fingerprint">{grouped(view.gateway.fingerprint)}</code>
            </p>
          )}
          {view.pairing !== null && view.pairing.wrong > 0 && <p className="hint">Wrong codes so far: {view.pairing.wrong} of 5.</p>}
        </div>
      )}
      {over && (
        <p className="remote-over" role="status">
          {over}
        </p>
      )}
      {elsewhere && <p className="hint">A pairing code is in force. Its QR code was shown when it was made: make a new one to see it, or stop it.</p>}
    </GroupCard>
  );
}
