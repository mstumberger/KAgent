// Calendar (calendar.md section 2): the connection to Google and the calendars KAgent may see. The client secret and the token
// stay in the daemon and your desktop keyring; this page only hears whether they exist.
import { applySettings } from "../../store";
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import CardState from "../form/CardState";
import { calendarApi } from "../calendar/api";
import { useCalendar } from "../calendar/useCalendar";
import Calendars from "../calendar/Calendars";
import Connection from "../calendar/Connection";
import "../calendar/calendar.css";

export default function CalendarSection({ title, description }: SectionProps) {
  const { settings, calendar, load, view, working, act, refresh, saveCalendar } = useCalendar();

  const connect = () =>
    void act("Connecting", async () => {
      const { url } = await calendarApi.connect();
      // The sign-in happens in the owner's browser; the daemon's callback tells this page when it is done.
      window.open(url, "_blank", "noopener");
      await refresh();
    }, "Google's sign-in opened in your browser.");
  const disconnect = () => void act("Disconnecting", async () => void (await calendarApi.disconnect(), await refresh()), "Disconnected. The token is revoked and deleted; your settings stay.");
  const saveClient = async (id: string, secret: string) => {
    await act("Saving the client", async () => {
      await calendarApi.setClient(id, secret);
      if (settings) applySettings({ ...settings, calendar: { ...calendar, clientId: id } });
      await refresh();
    }, "Client saved.");
  };

  return (
    <SectionPage title={title} description={description}>
      <CardState load={load}>
        <Connection view={view} clientId={calendar.clientId ?? ""} working={working} onSaveClient={saveClient} onConnect={connect} onDisconnect={disconnect} />
        <Calendars view={view} settings={calendar} onSave={(patch) => void saveCalendar(patch)} />
      </CardState>
    </SectionPage>
  );
}
