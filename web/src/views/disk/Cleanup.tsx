// The cleanup groups under "What can be freed" (docs/specs/health.md section 7.1): six collapsible cards, none listed until the owner presses List.
import { useEffect, useState } from "react";
import { api, ApiError } from "../../api";
import type { GroupStatus } from "./cleanup";
import Dupes from "./Dupes";
import GroupCard from "./GroupCard";

export default function Cleanup() {
  const [groups, setGroups] = useState<GroupStatus[] | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    let alive = true;
    api
      .get<{ groups: GroupStatus[] }>("/api/disk/cleanup")
      .then((r) => {
        if (alive) setGroups(r.groups);
      })
      .catch((e) => {
        if (alive) setError(e instanceof ApiError ? e.message : String(e));
      });
    return () => {
      alive = false;
    };
  }, []);
  return (
    <section className="dk-cleanup" aria-label="Developer caches, containers, models and large files">
      <h3>Developer caches, containers, models and large files</h3>
      <div className="hint cl-intro">Each group is read only when you press List. Nothing is removed unless you tick it and confirm, one group at a time.</div>
      {error && <div className="hc-error" role="alert">{error}</div>}
      {!groups && !error && <span className="hint">loading...</span>}
      {groups?.map((g) => <GroupCard key={g.id} initial={g} />)}
      <Dupes />
    </section>
  );
}
