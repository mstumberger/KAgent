// The Time view (time-tracker.md section 12.5): a day and a month on the owner's day files, with what the tracker recorded and what Jira
// has beside them. It writes the planned rows of the day file; Jira is written only by the owner's confirmed click in Review (section 13).
import { useEffect, useState } from "react";
import { useStore } from "../../store";
import { Page, PageHeader } from "../../components/page/Page";
import Day from "./Day";
import Month from "./Month";
import { addDays, addMonths, dayName, monthName, monthOf, today } from "./model";
import "./time.css";

export default function Time() {
  const [mode, setMode] = useState<"day" | "month">("day");
  const [date, setDate] = useState(today());
  const [month, setMonth] = useState(monthOf(today()));
  // The review notice opens a day (notices.md section 8): the store's item of this view is that date.
  const s = useStore();
  const opened = s.view === "time" ? s.placeId : null;
  useEffect(() => {
    if (opened && /^\d{4}-\d{2}-\d{2}$/.test(opened)) {
      setMode("day");
      setDate(opened);
    }
  }, [opened]);
  const step = (n: number) => (mode === "day" ? setDate(addDays(date, n)) : setMonth(addMonths(month, n)));
  return (
    <Page wide className="time-page">
      <PageHeader
        title="Time"
        description="What you worked on, what you plan to log, and what Jira already has. Jira is written only when you confirm a log, an update or a delete below."
        actions={
          <div className="time-modes" role="tablist" aria-label="Time view">
            {(["day", "month"] as const).map((m) => (
              <button key={m} role="tab" aria-selected={mode === m} className={mode === m ? "active" : ""} data-testid={`time-mode-${m}`} onClick={() => setMode(m)}>
                {m === "day" ? "Day" : "Month"}
              </button>
            ))}
          </div>
        }
      />
      <div className="time-nav">
        <button aria-label="Previous" data-testid="time-prev" onClick={() => step(-1)}>
          &lsaquo;
        </button>
        <strong data-testid="time-title">{mode === "day" ? dayName(date) : monthName(month)}</strong>
        <button aria-label="Next" data-testid="time-next" onClick={() => step(1)}>
          &rsaquo;
        </button>
        <button
          data-testid="time-today"
          onClick={() => {
            setDate(today());
            setMonth(monthOf(today()));
          }}
        >
          Today
        </button>
      </div>
      {mode === "day" ? (
        <Day date={date} review={!!opened && opened === date} />
      ) : (
        <Month
          month={month}
          onOpen={(d) => {
            setDate(d);
            setMode("day");
          }}
        />
      )}
    </Page>
  );
}
