// Tickets: a project's list and board (tickets.md section 6). The same list the agent manages with its `tickets` tool.
// It is read again whenever the daemon says a ticket changed (`ticketChanged`).
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, ApiError } from "../../api";
import { patch, setPlace, useStore } from "../../store";
import { type MoveBody, errorMessage, ticketsApi, type Change, type Kind, type Listing, type Missing, type NewTicket as NewBody, type Ticket, type TState } from "./api";
import Board from "./Board";
import Detail from "./Detail";
import List from "./List";
import NewTicket, { type Preset } from "./NewTicket";
import Review from "./Review";
import Signals from "./Signals";
import { KINDS, MODES, STATE_LABEL, addTarget, inProject, isMine, matches, readMode, storeMode, type Filters, type Mode } from "./model";
import "./tickets.css";
import Select from "../../settings/Select";
import { countRender } from "../../perfCount";

interface KnownProject {
  path: string;
  name: string;
  autoStart?: boolean;
}

/** The key `c` makes a ticket from anywhere in the view, unless a text is being typed. */
function typing(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  return !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);
}

export default function Tickets() {
  const s = useStore();
  countRender("Tickets");
  const [data, setData] = useState<Listing>({ projects: [], tickets: [] });
  const [known, setKnown] = useState<KnownProject[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [mode, setMode] = useState<Mode>(readMode);
  const [filters, setFilters] = useState<Filters>({ project: s.ticketsProject ?? "", label: "", text: "" });
  // The side menu's "Tickets" names a project: select it once, also when this view is already open.
  useEffect(() => {
    if (s.ticketsProject === null) return;
    setFilters((f) => ({ ...f, project: s.ticketsProject ?? "" }));
    patch({ ticketsProject: null });
  }, [s.ticketsProject]);
  // The open ticket is the address (`/tickets/<KEY>`, shell.md section 2).
  const selected = s.placeId;
  const setSelected = (key: string | null) => setPlace(key);
  // The New ticket panel: closed, or open with what a quick add brought along.
  const [adding, setAdding] = useState<Preset | null>(null);
  const [announce, setAnnounce] = useState("");
  // A move or a kind the daemon refused as not ready: the pane of that ticket opens with its questions (factory.md section 8.4).
  const [need, setNeed] = useState<{ key: string; state?: TState; kind?: Kind; missing?: Missing[] } | null>(null);

  // The switches of "start work on a move to todo" (factory.md section 12.2): a change of one changes what the list says.
  const switches = JSON.stringify((s.state?.settings?.desk as { auto?: unknown } | undefined)?.auto ?? {});
  // Read again whenever a ticket changed; an answer that arrives after a newer one is dropped.
  useEffect(() => {
    let live = true;
    ticketsApi.list().then(
      (list) => {
        if (!live) return;
        setData(list);
        setLoaded(true);
      },
      (e) => {
        if (live) setError(errorMessage(e));
      },
    );
    return () => {
      live = false;
    };
  }, [s.ticketsTick, switches]);
  useEffect(() => {
    let live = true;
    api.get<{ projects: KnownProject[]; added?: KnownProject[] }>("/api/projects").then(
      (r) => {
        if (live) setKnown([...(r.added ?? []), ...(r.projects ?? [])]);
      },
      () => {
        // a daemon without the route: only the projects that have tickets
      },
    );
    return () => {
      live = false;
    };
  }, [switches]);

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key !== "c" || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || typing(e.target)) return;
      e.preventDefault();
      setAdding({});
    };
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("keydown", key);
    };
  }, []);

  const projects = useMemo(() => {
    const out: { value: string; label: string }[] = [{ value: "", label: "All projects" }, { value: "inbox", label: "Inbox" }];
    const seen = new Set<string>();
    for (const p of [...data.projects.filter((p) => p.path).map((p) => ({ path: p.path as string, name: p.name })), ...(s.addedProjects ?? []).map((p) => ({ path: p.path, name: p.name })), ...known]) {
      if (seen.has(p.path)) continue;
      seen.add(p.path);
      out.push({ value: p.path, label: p.name });
    }
    return out;
  }, [data.projects, known, s.addedProjects]);
  const nameOf = useCallback((t: Ticket) => (filters.project ? undefined : data.projects.find((p) => p.path === t.project)?.name ?? "Inbox"), [data.projects, filters.project]);
  const labels = useMemo(() => [...new Set(data.tickets.flatMap((t) => t.labels))].sort(), [data.tickets]);
  const shown = useMemo(() => data.tickets.filter((t) => matches(t, filters) && (mode !== "mine" || isMine(t))), [data.tickets, filters, mode]);
  const open = data.tickets.find((t) => t.key === selected) ?? null;

  // The answer of a change has no `desk` word: the last one stays until the list is read again.
  const apply = (t: Ticket) => setData((d) => ({ ...d, tickets: d.tickets.map((x) => (x.key === t.key ? { ...t, desk: x.desk } : x)) }));
  const change = async (key: string, body: Change) => {
    apply(await ticketsApi.change(key, body));
  };
  const align = async (key: string, mark: string, action: "accept" | "dismiss") => {
    apply(await ticketsApi.align(key, mark, action));
  };
  const move = (key: string, state: TState) => {
    void ticketsApi.change(key, { state }).then(
      (t) => {
        apply(t);
        setAnnounce(`${key} moved to ${STATE_LABEL[state]}`);
        setError("");
      },
      (e) => {
        if (e instanceof ApiError && e.code === "not_ready") {
          setNeed({ key, state });
          setSelected(key);
          setError("");
          return;
        }
        setError(errorMessage(e));
      },
    );
  };
  const chooseKind = (t: Ticket, kind: Kind) => {
    void ticketsApi.change(t.key, { kind }).then(
      (next) => {
        apply(next);
        setAnnounce(`${t.key} is now: ${KINDS.find((k) => k.id === kind)?.label ?? kind}`);
        setError("");
      },
      (e) => {
        if (!(e instanceof ApiError && e.code === "not_ready")) {
          setError(errorMessage(e));
          return;
        }
        // The questions are the daemon's, asked for this draft.
        void ticketsApi.check({ kind, project: t.project, doneWhen: t.doneWhen }).then(
          (c) => {
            setNeed({ key: t.key, kind, missing: c.missing });
            setSelected(t.key);
            setError("");
          },
          (e2) => setError(errorMessage(e2)),
        );
      },
    );
  };
  const make = async (body: NewBody) => {
    const t = await ticketsApi.create(body);
    setData((d) => ({ ...d, tickets: [...d.tickets, t] }));
    setAnnounce(`${t.key} added to ${STATE_LABEL[t.state]}`);
  };
  const add = async (title: string, state: TState) => {
    // A work ticket needs a done-when line, so a quick add in a project opens the panel with the title (factory.md section 12.11).
    if (addTarget(filters.project)) {
      setAdding({ title, state, kind: "project" });
      return;
    }
    const t = await ticketsApi.create({ title, state, project: null });
    setData((d) => ({ ...d, tickets: [...d.tickets, t] }));
    setAnnounce(`${t.key} added to ${STATE_LABEL[state]}`);
  };
  const moveOut = async (key: string, body: MoveBody) => {
    const { ticket, from } = await ticketsApi.move(key, body);
    apply(from);
    setData((d) => ({ ...d, tickets: [...d.tickets.filter((t) => t.key !== ticket.key), ticket] }));
    setSelected(ticket.key);
    setAnnounce(`${key} moved: it is ${ticket.key} now`);
  };
  const remove = async (key: string) => {
    await ticketsApi.remove(key);
    setData((d) => ({ ...d, tickets: d.tickets.filter((t) => t.key !== key) }));
    setSelected(null);
  };
  function projectNameOf(t: Ticket): string {
    return data.projects.find((p) => p.path === t.project)?.name ?? "Inbox";
  }
  // The projects the board shows: each says whether a move to To do starts a plan in it.
  // The daemon's word on the switch: the listed project's, else (a project without tickets) the one of the projects' list.
  const isOn = useCallback((path: string) => !!(data.projects.find((p) => p.path === path)?.autoStart ?? known.find((p) => p.path === path)?.autoStart), [data.projects, known]);
  const autoPlan = (s.state?.settings?.desk as { autoPlan?: boolean } | undefined)?.autoPlan ?? true;
  const hint = useMemo(() => {
    const paths = new Set(shown.map((t) => t.project).filter((x): x is string => !!x));
    if (filters.project && filters.project !== "inbox") paths.add(filters.project);
    return [...paths].map((path) => ({ path, name: projects.find((x) => x.value === path)?.label ?? path, on: isOn(path) }));
  }, [shown, filters.project, projects, isOn]);
  const pick = { isSelf: (t: Ticket) => /^kagent$/i.test(projectNameOf(t)), choose: chooseKind };
  const choose = (m: Mode) => {
    setMode(m);
    storeMode(m);
  };
  // A finding of the session review may be the same as a ticket of KAgent's own that is still open (factory.md section 9.5).
  const joinable = data.tickets.filter((t) => t.state !== "done" && t.state !== "dropped" && (t.kind === "self" || /^kagent$/i.test(projectNameOf(t))));
  const siblings = open ? data.tickets.filter((t) => t.project === open.project) : [];
  const projectLabel = (t: Ticket) => projectNameOf(t);

  return (
    <div className={`tickets${open ? " with-detail" : ""}`}>
      <div className="tk-main">
        <div className="tk-head">
          <h2>Tickets</h2>
          <div className="tk-switch" role="group" aria-label="View">
            {MODES.map((m) => (
              <button key={m.id} type="button" aria-pressed={mode === m.id} onClick={() => choose(m.id)}>
                {m.label}
              </button>
            ))}
          </div>
          <span className="spacer" />
          <button type="button" className="primary" onClick={() => setAdding({})} title="New ticket (c)">
            New ticket
          </button>
        </div>
        {mode !== "review" && <div className="tk-filters">
          <Select aria-label="Project" value={filters.project} onChange={(e) => setFilters({ ...filters, project: e.target.value })}>
            {projects.map((p) => (
              <option key={p.value} value={p.value}>{p.label}</option>
            ))}
          </Select>
          <Select aria-label="Label" value={filters.label} onChange={(e) => setFilters({ ...filters, label: e.target.value })}>
            <option value="">All labels</option>
            {labels.map((l) => (
              <option key={l} value={l}>{l}</option>
            ))}
          </Select>
          <input type="search" placeholder="Filter tickets" aria-label="Filter tickets" value={filters.text} onChange={(e) => setFilters({ ...filters, text: e.target.value })} />
        </div>}
        {adding && <NewTicket key={`${adding.state ?? ""}:${adding.title ?? ""}`} preset={adding} projects={projects.filter((p) => p.value !== "" && p.value !== "inbox")} project={addTarget(filters.project) ?? ""} onCreate={make} onClose={() => setAdding(null)} plansAtOnceWhereOff={(folder) => autoPlan && !isOn(folder)} />}
        {error && <div className="tk-error" role="alert">{error}</div>}
        {mode !== "review" && <Signals tick={s.ticketsTick} onOpenTicket={setSelected} onChanged={() => patch({ ticketsTick: s.ticketsTick + 1 })} />}
        {mode !== "review" && loaded && data.tickets.filter((t) => inProject(t, filters.project)).length === 0 && <div className="tk-none">No tickets yet. Press c to add one.</div>}
        {mode === "review" ? (
          <Review joinable={joinable} onOpenTicket={setSelected} onTickets={() => patch({ ticketsTick: s.ticketsTick + 1 })} />
        ) : mode === "board" ? (
          <Board tickets={shown} selected={selected} projectName={nameOf} onOpen={setSelected} onMove={move} onAdd={add} pick={pick} hint={hint} />
        ) : (
          <List tickets={shown} only={mode === "mine" ? ["in_progress", "in_review"] : undefined} selected={selected} projectName={nameOf} onOpen={setSelected} onMove={move} onAdd={add} pick={pick} />
        )}
        <div className="tk-live" role="status" aria-live="polite">{announce}</div>
      </div>
      {open && <Detail key={open.key} ticket={open} siblings={siblings} projectName={projectLabel(open)} isSelf={pick.isSelf(open)} projects={projects.filter((p) => p.value !== "" && p.value !== "inbox")} onMoveOut={moveOut} onChange={change} onDelete={remove} onAlign={align} onOpenTicket={setSelected} onClose={() => { setSelected(null); setNeed(null); }} need={need && need.key === open.key ? need : null} onNeedDone={() => setNeed(null)} />}
    </div>
  );
}
