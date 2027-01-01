// Settings -> Security checks (security-checks.md section 13, ui-settings.md section 32): the switches, the owner's list with proof,
// runs and findings, and what was not checked. Everything from a checked thing is drawn as text.
import { useEffect, useRef, useState } from "react";
import { events } from "../../events";
import CardState from "../form/CardState";
import type { SectionProps } from "../registry";
import { madeFrom, secApi, why, type Kind, type Target } from "../seccheck/api";
import AddTarget from "../seccheck/AddTarget";
import ChangedOutside from "../seccheck/ChangedOutside";
import FindingItem from "../seccheck/FindingItem";
import Guide from "../seccheck/Guide";
import { projectsApi } from "../projects/api";
import SelfTestCard from "../seccheck/SelfTestCard";
import SwitchCard from "../seccheck/SwitchCard";
import TargetItem from "../seccheck/TargetItem";
import ThisPcCard from "../seccheck/ThisPcCard";
import TrustedCard from "../seccheck/TrustedCard";
import { Confirm, EmptyState, GroupCard, SectionPage } from "../ui";
import { useLoad } from "../useLoad";
import { saveError, saveSettings } from "../useSettingPatch";
import "../seccheck/seccheck.css";

export default function SecurityChecks({ title, description }: SectionProps) {
  const view = useLoad(secApi.overview, []);
  const targets = view.data?.targets ?? [];
  // Findings are read again when a run of any target changes.
  const runs = targets.map((t) => `${t.id}:${t.lastRun?.id}:${t.lastRun?.state}`).join();
  const found = useLoad(secApi.findings, [runs]);
  const known = useLoad(projectsApi.list, []);
  const projects = [...(known.data?.added ?? []), ...(known.data?.projects ?? [])].map((p) => ({ path: p.path, name: p.name }));
  const [guide, setGuide] = useState(false);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState("");
  const [removing, setRemoving] = useState<Target | null>(null);
  const running = targets.some((t) => t.lastRun?.state === "running");
  const refresh = () => {
    view.reload();
    found.reload();
  };

  // A change names the revision on the page, and the attack signs' lists are saved whole, so the controls wait until a save is read back:
  // `stale` is what was on the page then.
  const [lock, setLock] = useState<{ stale: unknown } | null>(null);
  const shown = useRef(view.data);
  shown.current = view.data;
  const saving = lock !== null && (lock.stale === null || (lock.stale === view.data && !view.error));
  const save = async (patch: object) => {
    setLock({ stale: null });
    await saveSettings("seccheck", madeFrom(shown.current?.revision, patch));
    const refused = saveError();
    setLock({ stale: shown.current });
    refresh();
    return refused;
  };
  const saveSigns = (patch: object) => save({ signs: patch });

  // The passes over a watched server or this computer happen on their own: the page looks again now and then.
  const watched = (view.data?.targets ?? []).filter((t) => t.signs?.on).map((t) => ({ target: t.id, behindProxy: !!t.signs?.behindProxy }));
  const watching = watched.length > 0 || !!view.data?.thisPc.on;
  useEffect(() => {
    if (!watching) return;
    const timer = setInterval(() => {
      view.reload();
    }, 30000);
    return () => {
      clearInterval(timer);
    };
  }, [watching]);

  // A request that is pending is watched too: a server's run is listed while it is being proved, before the request answers.
  useEffect(() => {
    if (!running && !busy) return;
    const timer = setInterval(() => {
      view.reload();
    }, 1000);
    return () => {
      clearInterval(timer);
    };
  }, [running, busy]);
  useEffect(() => {
    return events.on((ev) => {
      if (ev.type === "settingsChanged") view.reload();
    });
  }, []);

  /** While `run` is pending the page holds its target and looks again, so a run it started shows with its Stop. */
  const watch = <T,>(target: string, run: () => Promise<T>) => {
    setBusy(target);
    return run().finally(() => {
      setBusy("");
      refresh();
    });
  };
  /** One action on one target; a refusal stands on that target, word for word. */
  const act = (target: string, run: () => Promise<unknown>) => {
    setErrors((e) => ({ ...e, [target]: "" }));
    watch(target, run).catch((e: unknown) => setErrors((all) => ({ ...all, [target]: why(e) })));
  };
  const add = async (body: { kind: Kind; value: string; label: string }) => {
    await secApi.add(body);
    refresh();
  };

  const findings = found.data?.findings ?? [];
  const checks = view.data?.checks ?? [];
  const labelOf = (id: string) => targets.find((t) => t.id === id)?.label ?? id;
  return (
    <SectionPage title={title} description={description}>
      <CardState load={view}>
        {view.data && (
          <div className="sc-actions sc-guide-switch">
            <button type="button" aria-pressed={guide} onClick={() => setGuide(!guide)}>
              {guide ? "Back to the checks" : "Hardening guide"}
            </button>
          </div>
        )}
        {view.data && guide && <Guide />}
        {view.data && !guide && (
          <>
            {view.data.changedOutside && <ChangedOutside revision={view.data.revision} pending={view.data.pending} onDone={refresh} />}
            <SwitchCard enabled={view.data.enabled} cloudReports={view.data.cloudReports} saving={saving} onSave={save} />
            <GroupCard title="Your list">
              {targets.length === 0 && (
                <EmptyState
                  title="Nothing to check yet"
                  hint={`Add a code folder, a website or a server of yours below. KAgent then looks for weak spots in it and tells you what to do.${view.data.enabled ? "" : " Security checks are off until you switch them on above."}`}
                />
              )}
              {targets.map((t) => (
                <TargetItem
                  key={t.id}
                  target={t}
                  checks={checks}
                  watched={watched}
                  saving={saving}
                  onSigns={saveSigns}
                  enabled={view.data?.enabled ?? false}
                  busy={busy === t.id}
                  error={errors[t.id] || undefined}
                  onVerify={() => act(t.id, () => secApi.verify(t.id))}
                  onRun={(check) => act(t.id, () => secApi.run(t.id, check))}
                  onStop={(run) => act(t.id, () => secApi.stop(run))}
                  onRemove={() => setRemoving(t)}
                  onAudit={() => act(t.id, () => secApi.audit(t.id))}
                  onCloud={(on) => act(t.id, () => secApi.cloudCode(t.id, on))}
                  onDecoys={(make) => act(t.id, () => (make ? secApi.makeDecoys(t.id) : secApi.removeDecoys(t.id)))}
                />
              ))}
            </GroupCard>
            {targets.some((t) => t.kind === "server") && <TrustedCard trusted={view.data.trusted} saving={saving} onSigns={saveSigns} />}
            <ThisPcCard thisPc={view.data.thisPc} enabled={view.data.enabled} saving={saving} onSigns={saveSigns} />
            <AddTarget onAdd={add} />
            <GroupCard title="Findings">
              <CardState load={found}>
                {found.data && findings.length === 0 && <p className="hint">No findings. That is not proof of safety: see Not checked.</p>}
                {findings.map((f) => (
                  <FindingItem key={f.id} finding={f} target={labelOf(f.target)} projects={projects} onChanged={refresh} onRetest={() => watch(f.target, () => secApi.retest(f.id))} />
                ))}
              </CardState>
            </GroupCard>
            {view.data.enabled && <SelfTestCard />}
            <GroupCard title="Not checked">
              <ul className="sc-notchecked">
                {view.data.notChecked.map((line) => (
                  <li key={line}>{line}</li>
                ))}
              </ul>
              <p>
                <b>No findings is not proof of safety.</b>
              </p>
            </GroupCard>
          </>
        )}
      </CardState>
      {removing && (
        <Confirm
          danger
          title={`Remove ${removing.label}?`}
          body="Its run history, its findings and what was kept as evidence are deleted too. This cannot be undone. The folder, the site or the server itself is not touched."
          confirmLabel="Remove"
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const t = removing;
            setRemoving(null);
            act(t.id, () => secApi.remove(t.id));
          }}
        />
      )}
    </SectionPage>
  );
}
