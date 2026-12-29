// What both pages of remote access show while the view is read, or when it could not be.
import { GroupCard } from "../ui";
import type { useRemote } from "./useRemote";

export default function RemoteRead({ view, error, reload }: Pick<ReturnType<typeof useRemote>, "view" | "error" | "reload">) {
  return (
    <>
      {error && (
        <GroupCard>
          <p className="ui-inline-bad" data-error="view" role="alert">
            Remote access could not be read: {error}
          </p>
          <div className="row">
            <button type="button" onClick={() => void reload()}>
              Try again
            </button>
          </div>
        </GroupCard>
      )}
      {!view && !error && <p className="hint">Loading remote access...</p>}
    </>
  );
}
