// What a card shows while its value is read (ui-settings.md section 27, R13). The children are drawn once a read answered; write them
// so that they stand a missing value, `{load.data && ...}`, because React builds them before this component decides.
import type { ReactNode } from "react";

export default function CardState({ load, children }: { load: { data: unknown; error: string; loading: boolean; reload(): void }; children: ReactNode }) {
  const nothing = load.data === null;
  if (nothing && load.loading)
    return (
      <p className="hint" role="status">
        Loading...
      </p>
    );
  return (
    <>
      {load.error && (
        <div className="row ui-load-error">
          <span className="ui-inline-bad" role="alert">
            {load.error}
          </span>
          <button type="button" disabled={load.loading} onClick={() => load.reload()}>
            Try again
          </button>
        </div>
      )}
      {!(nothing && load.error) && children}
    </>
  );
}
