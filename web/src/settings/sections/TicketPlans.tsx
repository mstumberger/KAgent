// Coding agents -> Ticket plans: the desk (factory.md section 5.2) and the self queue (section 10).
import type { SectionProps } from "../registry";
import { SectionPage } from "../ui";
import DeskCard from "../coders/DeskCard";
import SelfQueueCard from "../coders/SelfQueueCard";
import "../coders/coders.css";

export default function TicketPlans({ title, description }: SectionProps) {
  return (
    <SectionPage title={title} description={description}>
      <DeskCard />
      <SelfQueueCard />
    </SectionPage>
  );
}
