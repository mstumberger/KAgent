// Calendar -> Morning report (calendar.md section 6).
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import CardState from "../form/CardState";
import { useLoad } from "../useLoad";
import { calendarApi, type ReportSettings } from "../calendar/api";
import { useCalendar } from "../calendar/useCalendar";
import { telegramApi } from "../telegram/api";
import Report from "../calendar/Report";
import "../calendar/calendar.css";

export default function MorningReport({ title, description }: SectionProps) {
  const { calendar, load, view, working, act, save } = useCalendar();
  const telegram = useLoad(() => telegramApi.status(), []);
  const saveReport = (patch: ReportSettings) => void save("calendar", { report: patch });
  const send = async () => (await act("Sending the report", () => calendarApi.report(true), "Report sent to the channels that are on.")) ?? { text: "", sent: [] };

  return (
    <SectionPage title={title} description={description}>
      <CardState load={load}>{null}</CardState>
      <CardState load={telegram}>{null}</CardState>
      <Report view={view} report={calendar.report ?? {}} telegramPaired={telegram.data?.paired === true} working={working} onSave={saveReport} onSend={send} />
    </SectionPage>
  );
}
