// Calendar -> Places and travel (calendar.md section 5). The Maps key stays in the daemon and your desktop keyring.
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import CardState from "../form/CardState";
import { calendarApi, type MapsTest } from "../calendar/api";
import { useCalendar } from "../calendar/useCalendar";
import Places from "../calendar/Places";
import "../calendar/calendar.css";

export default function CalendarPlaces({ title, description }: SectionProps) {
  const { calendar, load, view, working, act, refresh, saveCalendar } = useCalendar();

  const setKey = async (key: string | null) => {
    await act("Maps key", async () => void (await calendarApi.setMapsKey(key), await refresh()), key === null ? "Maps key deleted." : "Maps key saved.");
  };
  const testKey = async (): Promise<MapsTest> => (await act("Testing the key", calendarApi.testMaps)) ?? { ok: false, error: "No answer from the daemon" };

  return (
    <SectionPage title={title} description={description}>
      <CardState load={load}>{null}</CardState>
      <Places view={view} settings={calendar} working={working} onKey={setKey} onTest={testKey} onSave={(patch) => void saveCalendar(patch)} />
    </SectionPage>
  );
}
