// The rare settings of a card, folded away (ui-settings.md section 27, R3). Also used as "More" for a long explanation.
import type { ReactNode } from "react";

export default function Advanced({ children, label = "Advanced", open }: { children: ReactNode; label?: string; open?: boolean }) {
  return (
    <details className="ui-advanced" open={open}>
      <summary>{label}</summary>
      {children}
    </details>
  );
}
