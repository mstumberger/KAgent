// The hardening guide (security-checks.md section 20.5): each point with why, the check that covers it and what its last run said for each
// target, or "by hand". Nothing here says that anything is safe.
import CardState from "../form/CardState";
import { Badge, GroupCard } from "../ui";
import { useLoad } from "../useLoad";
import { secApi } from "./api";

export default function Guide() {
  const guide = useLoad(secApi.guide, []);
  return (
    <GroupCard title="Hardening guide" description="What to do to make your things harder to break into. A check that found nothing is not proof of safety.">
      <CardState load={guide}>
        <ol className="sc-guide">
          {guide.data?.points.map((p) => (
            <li key={p.id}>
              <div className="sc-head">
                <h4>{p.point}</h4>
                {p.check ? <Badge tone="accent">Check: {p.check}</Badge> : <Badge tone="neutral">By hand</Badge>}
              </div>
              <p>{p.why}</p>
              <p className="hint">By hand: {p.howToCheckByHand}</p>
              {p.results.length > 0 && (
                <ul>
                  {p.results.map((r, i) => (
                    <li key={i}>
                      {r.target}: {r.said}
                    </li>
                  ))}
                </ul>
              )}
            </li>
          ))}
        </ol>
      </CardState>
    </GroupCard>
  );
}
