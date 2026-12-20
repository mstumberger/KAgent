// Settings -> Time tracker (time-tracker.md section 9): the one place the tracker can be switched on, what it records, and Today.
import { useState } from "react";
import { notify } from "../../components/toasts";
import { useStore } from "../../store";
import { deleteEverything, forgetMinutes, pauseTracker, recordNow, refreshTracker, resumeTracker, useTracker, type TrackerState } from "../../tracker";
import type { SectionProps } from "../registry";
import { Confirm, GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import { Hours, Scope } from "../tracker/Scope";
import Breaks from "../tracker/Breaks";
import Evidence from "../tracker/Evidence";
import Jira from "../tracker/Jira";
import Logging from "../tracker/Logging";
import Mirror from "../tracker/Mirror";
import { Current, Switching } from "../tracker/Tickets";
import Today from "../tracker/Today";
import "../tracker/tracker.css";

const STATE: Record<TrackerState, string> = {
  off: "Off",
  recording: "Recording now",
  paused: "Paused",
  outsideHours: "Outside your work hours: nothing is recorded",
  locked: "The screen is locked: nothing is recorded",
  idle: "You are away: nothing is recorded",
  noWindow: "No window has the focus",
  unavailable: "Not available",
};

function Switch() {
  const cfg = useStore().state?.settings?.tracker ?? {};
  const v = useTracker();
  const { save } = useSettingPatch();
  const on = cfg.enabled ?? false;
  const state = v?.state ?? "off";
  const unreadable = v?.support.reader === "none";
  return (
    <GroupCard title="Time tracker" description="Off until you switch it on, here, and only here. A chip in the title bar and the tray say while it records.">
      <Row label="Record my time" hint="Which application and window you work in, while you are at the machine and inside your work hours.">
        <Toggle title="Record my time" checked={on} onChange={(enabled) => void save("tracker", { enabled }).then(() => refreshTracker())} />
      </Row>
      {on && (
        <Row label="State">
          <div className="trk-status" data-state={state}>
            <span data-testid="tracker-state">{state === "unavailable" ? (v?.reason ?? "Not available on this session") : STATE[state]}</span>
            {state === "paused" ? (
              <button onClick={() => void resumeTracker()}>Resume</button>
            ) : (
              state !== "unavailable" && (
                <>
                  <button onClick={() => void pauseTracker(30)}>Pause 30 min</button>
                  <button onClick={() => void pauseTracker()}>Pause until resumed</button>
                </>
              )
            )}
            {state === "outsideHours" && <button onClick={() => void recordNow()}>Record now</button>}
          </div>
        </Row>
      )}
      <Row label="This session" hint="Which windows KAgent can read here.">
        <span data-testid="tracker-support">
          {unreadable ? (v?.support.note ?? "Not available on this session.") : v ? (v.support.reader === "x11" ? "X11: the focused window is read with xprop." : "GNOME on Wayland: through the Window Calls extension.") : "..."}
        </span>
      </Row>
    </GroupCard>
  );
}

function FirstRun() {
  return (
    <GroupCard title="What is recorded, and where" description="Read this before you switch it on.">
      <ul className="hint">
        <li>Recorded: the application and the title of the window you are working in, its project and git branch when it is a terminal or an IDE, and when.</li>
        <li>Never recorded: what is on the screen, what you type. Other tools' files (git, shell history, browser history and so on) are read only for the Evidence sources you switch on, each one by itself. Locked, idle, paused or outside your hours: nothing at all.</li>
        <li>It stays in a file on this machine (tracker.sqlite). No route sends it anywhere. No model sees it unless you ask one about your time, and then only totals: a cloud model is asked about first.</li>
        <li>You can pause it with one click, forget the last minutes, delete an activity, or delete everything. Raw activities older than the days below are deleted every day.</li>
      </ul>
    </GroupCard>
  );
}

function Data() {
  const cfg = useStore().state?.settings?.tracker ?? {};
  const { save } = useSettingPatch();
  const [days, setDays, dirty] = useDraft(String(cfg.keepDays ?? 90));
  const [ask, setAsk] = useState(false);
  const valid = /^\d{1,4}$/.test(days.trim()) && Number(days) <= 3650;
  return (
    <GroupCard title="Your data" description="Raw activities are kept for a time, then deleted every day. 0 keeps them.">
      <Row label="Keep raw activities for" hint="Days (0 to 3650).">
        <input aria-label="Keep days" value={days} onChange={(e) => setDays(e.target.value)} style={{ width: 90 }} />
      </Row>
      <div className="row">
        <button className="primary" disabled={!dirty || !valid} onClick={() => void save("tracker", { keepDays: Number(days) })}>
          Save retention
        </button>
        <button
          onClick={() =>
            void forgetMinutes(15).then(
              (r) => notify(`Forgot the last 15 minutes (${r.deleted} deleted, ${r.cut} cut).`, "info"),
              (e) => notify(`Forget failed: ${e instanceof Error ? e.message : String(e)}`),
            )
          }
        >
          Forget the last 15 minutes
        </button>
        <button className="danger" onClick={() => setAsk(true)}>
          Delete everything
        </button>
      </div>
      {ask && (
        <Confirm
          title="Delete everything?"
          body="Every recorded activity is deleted from this machine. This cannot be undone."
          confirmLabel="Delete everything"
          danger
          onCancel={() => setAsk(false)}
          onConfirm={() => {
            setAsk(false);
            void deleteEverything().then(
              () => notify("Everything the tracker recorded was deleted.", "info"),
              (e) => notify(`Delete failed: ${e instanceof Error ? e.message : String(e)}`),
            );
          }}
        />
      )}
    </GroupCard>
  );
}

export default function TimeTracker({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <FirstRun />
      <Switch />
      <Hours />
      <Scope />
      <Current />
      <Switching />
      <Breaks />
      <Evidence />
      <Jira />
      <Logging />
      <Mirror />
      <Data />
      <Today />
    </SectionPage>
  );
}
