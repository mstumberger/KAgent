// The state of one thing in words, its facts and one main action (ui-settings.md section 4).
import type { ReactNode } from "react";
import { Badge, type BadgeTone } from "../ui";
import "./parts.css";

export interface StatusCardProps {
  title: string;
  state: { label: string; tone: BadgeTone };
  text?: ReactNode;
  facts?: { label: string; value: ReactNode }[];
  action?: ReactNode;
  children?: ReactNode;
}

export default function StatusCard({ title, state, text, facts, action, children }: StatusCardProps) {
  return (
    <section className="ui-card ui-status-card" aria-label={title}>
      <header className="ui-status-head">
        <h3>{title}</h3>
        <Badge tone={state.tone}>{state.label}</Badge>
        {action && <div className="ui-status-action">{action}</div>}
      </header>
      {text && <p className="hint">{text}</p>}
      {facts && facts.length > 0 && (
        <dl className="ui-facts">
          {facts.map((f) => (
            <div key={f.label}>
              <dt>{f.label}</dt>
              <dd>{f.value}</dd>
            </div>
          ))}
        </dl>
      )}
      {children}
    </section>
  );
}
