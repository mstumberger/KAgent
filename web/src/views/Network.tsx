// The Network view (network-guard.md sections 14 and 21, ui-settings.md section 23): the state of the owner's own LAN and the owner's buttons.
// A button changes the router only after its confirm sheet. The cards read again every 15 s while the view is mounted and the page is shown; a connection read happens only when
// the owner asks.
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, type Alert } from "../api";
import { Page, PageHeader } from "../components/page/Page";
import ActSheet from "./network/ActSheet";
import { Devices, Threats } from "./network/ActionCards";
import { Blocks, BlockingCard, ListsCard } from "./network/BlockCards";
import Connections from "./network/Connections";
import { Interfaces, Status, TopCard, routerState } from "./network/Cards";
import type { Act } from "./network/actions";
import { pollMs, read, type Block, type Device, type Lists, type Overview, type Rate, type Top } from "./network/api";
import { readRouter, type NetState } from "./network/routerApi";
import "./network/network.css";

const text = (e: unknown) => (e instanceof ApiError ? e.message : String(e));

export default function Network() {
  const [net, setNet] = useState<NetState | null>(null);
  const [o, setO] = useState<Overview | null>(null);
  const [devices, setDevices] = useState<Device[] | null>(null);
  const [rates, setRates] = useState<Rate[] | null>(null);
  const [ratesError, setRatesError] = useState("");
  const [blocks, setBlocks] = useState<Block[] | null>(null);
  const [lists, setLists] = useState<Lists | null>(null);
  const [alerts, setAlerts] = useState<Alert[] | null>(null);
  const [top, setTop] = useState<Top[] | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [act, setAct] = useState<Act | null>(null);
  const [done, setDone] = useState("");
  const alive = useRef(true);
  const running = useRef(false);

  const refresh = useCallback(async (full: boolean) => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    const keep = <T,>(set: (v: T) => void) => (v: T) => {
      if (alive.current) set(v);
    };
    try {
      let configured = true;
      if (full) {
        try {
          const n = await readRouter();
          if (!alive.current) return;
          setNet(n);
          configured = n.configured;
        } catch (e) {
          if (alive.current) setError(text(e));
        }
      }
      // Without a router nothing else is asked: the cards say "not set up" (no request, no empty list that looks like "all clear").
      if (!configured) return;
      const [ov, dv, bl, ls, al, tp] = await Promise.allSettled([read.overview(), read.devices(), read.blocks(), read.lists(), read.alerts(), read.top()]);
      if (!alive.current) return;
      if (ov.status === "fulfilled") {
        keep(setO)(ov.value);
        setError("");
      } else setError(text(ov.reason));
      if (dv.status === "fulfilled") keep(setDevices)(dv.value);
      if (bl.status === "fulfilled") keep(setBlocks)(bl.value);
      if (ls.status === "fulfilled") keep(setLists)(ls.value);
      if (al.status === "fulfilled") keep(setAlerts)(al.value);
      if (tp.status === "fulfilled") keep(setTop)(tp.value);
      if (ov.status === "fulfilled" && ov.value.router.ok) {
        try {
          keep(setRates)(await read.rates());
          keep(setRatesError)("");
        } catch (e) {
          keep(setRatesError)(text(e));
        }
      } else {
        keep(setRates)(null);
      }
    } finally {
      running.current = false;
      if (alive.current) setBusy(false);
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    void refresh(true);
    // window.setInterval: the idle page stops it and reads once on return (idle.ts). A hidden page reads nothing.
    const t = window.setInterval(() => {
      if (!document.hidden) void refresh(false);
    }, pollMs());
    return () => {
      alive.current = false;
      window.clearInterval(t);
    };
  }, [refresh]);

  const again = useCallback(() => void refresh(false), [refresh]);
  const state = routerState(net, o);
  return (
    <Page className="network">
      <PageHeader
        title="Network"
        description="Your own home network, as the router and KAgent's rules see it. Every change asks you first, and ends by itself."
        actions={
          <button disabled={busy} onClick={() => void refresh(true)}>
            {busy ? "Reading..." : "Check again"}
          </button>
        }
      />
      <Status state={state} net={net} o={o} error={error} />
      {done && <p className="net-state ok" role="status" data-state="done">{done}</p>}
      <BlockingCard o={o} state={state} onAct={setAct} reload={again} />
      <Threats alerts={state === "unset" ? [] : alerts} state={state} onAct={setAct} reload={again} />
      <Devices devices={state === "unset" ? [] : devices} state={state} onAct={setAct} reload={again} />
      <Connections devices={devices ?? []} state={state} onAct={setAct} />
      <Interfaces rates={rates} state={state} error={ratesError} />
      <Blocks blocks={state === "unset" ? [] : blocks} devices={devices} state={state} reload={again} />
      <ListsCard lists={lists} state={state} onAct={setAct} />
      <TopCard top={top} />
      {act && (
        <ActSheet
          act={act}
          caps={o?.blocking.caps}
          onClose={() => setAct(null)}
          onDone={(m) => {
            setAct(null);
            setDone(m);
            again();
          }}
        />
      )}
    </Page>
  );
}
