// Live voice sessions whose usage was not reported (usage.md section 14): voice ran, its cost is unknown. Never shown as 0.
import { GroupCard } from "../ui";
import { duration, type LiveNotReported } from "./report";

export default function LiveNotReportedCard({ sessions }: { sessions: LiveNotReported[] }) {
  return (
    <GroupCard title="Live voice: not reported" description="Voice ran in these sessions, but the live model reported no usage, so its tokens and cost are unknown (not 0).">
      <table className="up-table" data-live="not-reported">
        <thead>
          <tr>
            <th>Day</th>
            <th>Model</th>
            <th className="num">Time</th>
            <th>Usage</th>
          </tr>
        </thead>
        <tbody>
          {sessions.map((s) => (
            <tr key={`${s.day}/${s.session}/${s.model}`} data-session={s.session}>
              <td>{s.day}</td>
              <td>
                {s.providerName} {s.model}
                <span className="up-voice-mark" data-mark="voice">
                  voice
                </span>
              </td>
              <td className="num" data-col="seconds">
                {duration(s.seconds)}
              </td>
              <td data-col="usage">not reported</td>
            </tr>
          ))}
        </tbody>
      </table>
    </GroupCard>
  );
}
