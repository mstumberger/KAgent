// The context ring of the composer and its card (context.md section 3): how much of the model's window the last request used,
// split into its parts (system prompt, tools, summary, messages, tool calls and results, reasoning, notes), the conversation's
// tokens, the plan's tightest limit, and "Compact conversation". Hover opens the card, a click pins it, Escape closes it.
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { api } from "../api";
import { chargeText, contextLevel, percentText, readContext, spentText, tokenText, useContextUsage, type ContextUsage } from "../contextUsage";
import { amount, dollars, percent, providerOfRef, usageOf, useUsage } from "../usage";
import { showView } from "../store";
import { NotSentBlock, PartList, RoomRow, useContextDetail } from "./ContextDetail";
import { LeaveProvider, useLeaveActions } from "./LeftOut";
import "./context.css";

const R = 6.5;
const C = 2 * Math.PI * R;

/** The prompt's parts (context.md section 6.4): read from the provider's cache, written to it, uncached; empty when the provider
 *  reported no cache use. A part that is 0 is left out; the uncached part only when one of the other two is there. */
function cacheParts(input: number, read: number, written: number): string {
  const parts: string[] = [];
  if (read > 0) parts.push(`${tokenText(read)} read from cache`);
  if (written > 0) parts.push(`${tokenText(written)} written to cache`);
  const uncached = Math.max(0, input - read - written);
  if (parts.length > 0 && uncached > 0) parts.push(`${tokenText(uncached)} uncached`);
  return parts.join(", ");
}

/** The plan's row: the tightest limit of the provider that answered. */
function PlanRow({ model }: { model: string }) {
  const provider = usageOf(useUsage(), providerOfRef(model));
  const limit = provider?.tightest ?? null;
  return (
    <div className="cx-row" data-row="plan">
      <span className="cx-key">Plan</span>
      <span className="cx-val">{limit ? `${limit.name} ${amount(limit) || percent(limit)}` : "No limit known"}</span>
    </div>
  );
}

/** The card of one view. */
export function ContextCard({ view, running, onCompacted, onClose }: { view: ContextUsage; running: boolean; onCompacted: () => void; onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // The owner's choice of what the bar is a share of; null follows the view (context.md section 3).
  const [scale, setScale] = useState<"window" | "used" | null>(null);
  const shown = scale ?? (view.used < view.window * 0.15 ? "used" : "window");
  const [again, setAgain] = useState(0);
  const detail = useContextDetail(view.sessionId, again);
  const leave = useLeaveActions(view, running, () => setAgain((n) => n + 1));
  const leftOut = detail?.notSent?.leftOut?.length ?? 0;
  // The open rows, by part and item id: they stay open across a re-read.
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const toggle = (key: string) =>
    setOpen((was) => {
      const next = new Set(was);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const jump = (index: number) => {
    onClose();
    window.dispatchEvent(new CustomEvent("kagent-jump-message", { detail: index }));
  };
  const t = view.total;
  const whole = view.window > 0 ? view.window : view.used;
  const barWhole = view.window > 0 && shown === "used" ? view.used : whole;
  const compact = async () => {
    setBusy(true);
    setError("");
    try {
      await api.post(`/api/sessions/${encodeURIComponent(view.sessionId)}/compact`, {});
      onCompacted();
      setAgain((n) => n + 1);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="cx">
      <PlanRow model={view.model} />
      <div className="cx-row" data-row="session">
        <span className="cx-key">Session</span>
        <span className="cx-val" title={t.costUsd !== null ? "As the provider reports it on its answers: not an estimate" : undefined}>
          {t.costUsd !== null ? `${dollars(t.costUsd)} reported` : `${t.requests} ${t.requests === 1 ? "request" : "requests"}`}
        </span>
      </div>
      {(view.cost || spentText(t)) && (
        <div className="cx-row" data-row="cost">
          <span className="cx-key">Cost</span>
          <span className="cx-val" title="≈ is an estimate from the model's price per million tokens; a cost the provider reported is shown as it is">
            {view.cost && <span data-cost="request">{chargeText(view.cost)} this request</span>}
            {view.cost && spentText(t) && <span className="cx-dim"> · </span>}
            {spentText(t) && <span data-cost="conversation">{spentText(t)} this conversation</span>}
          </span>
        </div>
      )}
      <div className="cx-row" data-row="tokens">
        <span className="cx-key">Tokens</span>
        <span className="cx-val cx-tokens">
          <span title="Prompt tokens sent in this conversation: read from the provider's cache, written to it, and uncached">
            ↑ <b>{tokenText(t.input)}</b>
            {cacheParts(t.input, t.cached, t.written ?? 0) && <span className="cx-dim"> ({cacheParts(t.input, t.cached, t.written ?? 0)})</span>}
          </span>
          <span title="Tokens the model wrote in this conversation">
            ↓ <b>{tokenText(t.output)}</b>
            {t.reasoning > 0 && <span className="cx-dim"> ({tokenText(t.reasoning)} reasoning)</span>}
          </span>
        </span>
      </div>
      <div className="cx-sep" />
      <div className="cx-title">Context</div>
      <div className="cx-bar" role="img" aria-label={`${percentText(view.used, whole)} of ${tokenText(whole)} used`}>
        {view.parts.map((p) => (
          <i key={p.id} className={`cx-seg cx-${p.id}`} data-part={p.id} style={{ width: `${barWhole > 0 ? Math.min(100, (p.tokens / barWhole) * 100) : 0}%` }} />
        ))}
      </div>
      {view.window > 0 && (
        <div className="cx-scale" role="group" aria-label="The bar shows a share">
          {(["window", "used"] as const).map((s) => (
            <button key={s} type="button" aria-pressed={shown === s} onClick={() => setScale(s)}>
              {s === "window" ? "of the window" : "of what is used"}
            </button>
          ))}
        </div>
      )}
      <div className="cx-total">
        <b data-total>{view.window > 0 ? percentText(view.used, view.window) : tokenText(view.used)}</b>
        <span className="cx-dim">{view.window > 0 ? tokenText(view.window) : "window not known"}</span>
      </div>
      {(leftOut > 0 || leave.applies) && (
        <div className="cx-meta" data-left-count>
          {leftOut > 0 && <span>{leftOut} left out of this conversation</span>}
          {leftOut > 0 && leave.applies && <span> · </span>}
          {leave.applies && <span data-applies>Applies to the next request</span>}
        </div>
      )}
      {leave.error && (
        <div className="cx-error" role="alert">
          {leave.error}
        </div>
      )}
      <LeaveProvider value={leave.actions}>
        <div className="cx-list">
          <PartList parts={view.parts} tools={view.tools} detail={detail} whole={whole} open={open} toggle={toggle} jump={jump} />
          {view.window > 0 && <RoomRow row="free" label="Free" tokens={Math.max(0, view.window - view.used)} whole={whole} />}
          {view.compactAt > view.used && <RoomRow row="compact-left" label="Before it compacts" tokens={view.compactAt - view.used} whole={whole} />}
          {(detail?.groups?.length ?? 0) > 0 && <div className="cx-meta" data-estimates>Sizes of items are estimates by characters.</div>}
          {detail?.notSent && <NotSentBlock notSent={detail.notSent} open={open.has("notSent")} toggle={() => toggle("notSent")} />}
          {view.compactAt > 0 && <div className="cx-meta" data-compact-at>Compacts at {tokenText(view.compactAt)}</div>}
          {!view.measured && <div className="cx-meta" data-estimated>Estimated: no answer measured yet</div>}
        </div>
      </LeaveProvider>
      {error && (
        <div className="cx-error" role="alert">
          {error}
        </div>
      )}
      <div className="cx-sep" />
      <button type="button" className="cx-action" disabled={busy || running} title={running ? "Wait for the turn to end" : undefined} onClick={() => void compact()}>
        {busy ? "Compacting..." : "Compact conversation"}
      </button>
      <button type="button" className="cx-action" onClick={() => showView("settings", "usage")}>
        View usage...
      </button>
    </div>
  );
}

/** The ring in the composer's bar, with its card. */
export default function ContextRing({ sessionId, running }: { sessionId: string | null; running: boolean }) {
  const view = useContextUsage(sessionId);
  const [open, setOpen] = useState(false);
  const [pinned, setPinned] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const id = useId();

  // The card hangs from the ring's right edge; in a narrow window it is moved and narrowed until it is inside the chat column
  // (what lies left of the column, the sidebar, is drawn over it).
  useLayoutEffect(() => {
    if (!open) return;
    const place = () => {
      const el = card.current;
      if (!el) return;
      const area = root.current?.closest(".chat-main")?.getBoundingClientRect();
      const min = (area?.left ?? 0) + 8;
      el.style.right = "0px";
      el.style.maxWidth = area ? `${Math.min(area.width - 16, window.innerWidth - 24)}px` : "";
      const left = el.getBoundingClientRect().left;
      if (left < min) el.style.right = `${left - min}px`;
    };
    place();
    window.addEventListener("resize", place);
    return () => {
      window.removeEventListener("resize", place);
    };
  }, [open]);

  // A conversation that opens shows its view; the card reads it again when it opens.
  useEffect(() => {
    if (sessionId) void readContext(sessionId);
  }, [sessionId]);
  useEffect(() => {
    if (open && sessionId) void readContext(sessionId);
  }, [open, sessionId]);
  useEffect(() => {
    if (!open) return;
    const close = () => {
      setOpen(false);
      setPinned(false);
    };
    const outside = (e: Event) => {
      if (!root.current?.contains(e.target as Node)) close();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    document.addEventListener("mousedown", outside);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("mousedown", outside);
      document.removeEventListener("keydown", key);
    };
  }, [open]);

  const dismiss = () => {
    setOpen(false);
    setPinned(false);
  };
  if (!sessionId) return null;
  const f = view && view.window > 0 ? Math.min(1, view.used / view.window) : 0;
  const level = view ? contextLevel(view) : "fine";
  const label = !view ? "Context" : view.window > 0 ? `Context: ${percentText(view.used, view.window)} of ${tokenText(view.window)}` : `Context: ${tokenText(view.used)} tokens`;
  // A click inside the card pins it: a part that closes makes the card shorter, and it must not close under the pointer.
  return (
    <span
      ref={root}
      className="cx-wrap"
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => {
        if (!pinned) setOpen(false);
      }}
    >
      <button
        type="button"
        className={`pics-btn cx-ring cx-ring-${level}`}
        aria-label={label}
        title={label}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        data-fraction={f.toFixed(2)}
        data-level={level}
        onClick={(e) => {
          e.stopPropagation();
          setPinned(!pinned);
          setOpen(!pinned);
        }}
      >
        <svg width="18" height="18" viewBox="0 0 16 16" aria-hidden="true">
          <circle className="cx-track" cx="8" cy="8" r={R} fill="none" strokeWidth="2" />
          {f > 0 && <circle className="cx-fill" cx="8" cy="8" r={R} fill="none" strokeWidth="2" strokeLinecap="round" strokeDasharray={C} strokeDashoffset={C * (1 - f)} transform="rotate(-90 8 8)" />}
        </svg>
      </button>
      {open && (
        <div ref={card} id={id} className="cx-card" role="dialog" aria-label="Context usage" onClick={() => setPinned(true)}>
          {view ? <ContextCard view={view} running={running} onCompacted={() => void readContext(sessionId)} onClose={dismiss} /> : <div className="cx-meta">Reading the context...</div>}
        </div>
      )}
    </span>
  );
}
