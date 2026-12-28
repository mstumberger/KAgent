// Settings -> Time tracker -> Jira (time-tracker.md sections 12 and 13, tickets.md section 16.1).
import Jira from "../tracker/Jira";
import Logging from "../tracker/Logging";
import Mirror from "../tracker/Mirror";
import type { SectionProps } from "../registry";
import TrackerOff from "../tracker/Off";
import { SectionPage } from "../ui";
import "../tracker/tracker.css";

export default function TrackerJira({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <TrackerOff />
      <Jira />
      <Logging />
      <Mirror />
    </SectionPage>
  );
}
