// Coding agents -> Limits and worktrees (coders.md sections 5, 7.5 and 8): the time limit, the start cap and the binaries, the
// worktrees and notices, and the conversations the tools kept.
import { type FormEvent } from "react";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { Field, GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import type { CodersSettings } from "../coders/api";
import HistoryCard from "../coders/HistoryCard";
import RunsCard from "../coders/RunsCard";
import { useCoders } from "../coders/useCoders";
import CardState from "../form/CardState";
import Select from "../Select";
import "../coders/coders.css";

export default function CoderLimits({ title, description }: SectionProps) {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const section = settings?.coders as CodersSettings | undefined;
  const load = useCoders();
  const view = load.data;
  const [timeout, setTimeoutMin, timeoutDirty] = useDraft(String(section?.timeoutMin ?? 60));
  const [cap, setCap, capDirty] = useDraft(String(section?.launchesPerMinute ?? 6));
  const [profile, setProfile, profileDirty] = useDraft(section?.defaultProfile ?? "claude-edit");
  const [claude, setClaude, claudeDirty] = useDraft(section?.claudeBinary ?? "");
  const [agy, setAgy, agyDirty] = useDraft(section?.agyBinary ?? "");
  const [opencode, setOpencode, opencodeDirty] = useDraft(section?.opencodeBinary ?? "");
  const [codex, setCodex, codexDirty] = useDraft(section?.codexBinary ?? "");
  const timeoutOk = Number.isInteger(Number(timeout)) && Number(timeout) >= 1 && Number(timeout) <= 1440;
  const capOk = Number.isInteger(Number(cap)) && Number(cap) >= 1 && Number(cap) <= 30;
  const binaryOk = (v: string) => v === "" || v.startsWith("/");
  const dirty = timeoutDirty || capDirty || profileDirty || claudeDirty || agyDirty || opencodeDirty || codexDirty;
  const valid = timeoutOk && capOk && binaryOk(claude) && binaryOk(agy) && binaryOk(opencode) && binaryOk(codex);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!dirty || !valid) return;
    void save("coders", { defaultProfile: profile, timeoutMin: Number(timeout), launchesPerMinute: Number(cap), claudeBinary: claude.trim(), agyBinary: agy.trim(), opencodeBinary: opencode.trim(), codexBinary: codex.trim() }).then(() => load.reload());
  };
  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Limits" description="One form for the rows below. A run that goes on longer than the time limit is stopped and reported as failed.">
        {load.error && <CardState load={load}>{null}</CardState>}
        <form className="ui-form" onSubmit={submit}>
          <Field label="Default profile" hint="Used when a call names none.">
            <Select aria-label="Default profile" value={profile} disabled={!settings} onChange={(e) => setProfile(e.target.value)}>
              {[...new Set([profile, ...(view?.profiles.map((p) => p.name) ?? [])])].map((n) => (
                <option key={n} value={n}>
                  {view?.profiles.some((p) => p.name === n && p.skipPermissions) ? `${n} (skips the tool's checks)` : n}
                </option>
              ))}
            </Select>
          </Field>
          <Field label="Time limit (minutes)" hint="1 to 1440. The default is 60.">
            <input type="number" min={1} max={1440} step={1} aria-label="Time limit in minutes" value={timeout} disabled={!settings} onChange={(e) => setTimeoutMin(e.target.value)} />
          </Field>
          <Field label="Starts per minute" hint="1 to 30. A model that loops cannot burn your subscription.">
            <input type="number" min={1} max={30} step={1} aria-label="Starts per minute" value={cap} disabled={!settings} onChange={(e) => setCap(e.target.value)} />
          </Field>
          <div className="cd-bins">
            <Field label="Claude Code binary" hint="Empty: claude on PATH.">
              <input type="text" aria-label="Claude Code binary" placeholder="/home/you/.local/bin/claude" value={claude} disabled={!settings} onChange={(e) => setClaude(e.target.value)} />
            </Field>
            <Field label="Antigravity binary" hint="Empty: agy on PATH.">
              <input type="text" aria-label="Antigravity binary" value={agy} disabled={!settings} onChange={(e) => setAgy(e.target.value)} />
            </Field>
            <Field label="OpenCode binary" hint="Empty: opencode on PATH.">
              <input type="text" aria-label="OpenCode binary" value={opencode} disabled={!settings} onChange={(e) => setOpencode(e.target.value)} />
            </Field>
            <Field label="Codex binary" hint="Empty: codex on PATH. The path belongs to the tool, never to a profile.">
              <input type="text" aria-label="Codex binary" value={codex} disabled={!settings} onChange={(e) => setCodex(e.target.value)} />
            </Field>
          </div>
          <div className="row">
            <button className="primary" type="submit" disabled={!dirty || !valid || busy || !settings}>
              Save
            </button>
            {dirty && !valid && <span className="ui-inline-bad">The limits are whole numbers in their range; a binary is empty or an absolute path.</span>}
          </div>
        </form>
        <Row label="Login shell" hint="Run the tool through your login shell, as in your terminal. Turn it on if the Test on the page Coding agents says the tool is not logged in but it is in a terminal.">
          <Toggle checked={section?.loginShell ?? false} label="Login shell" disabled={!settings || busy} onChange={(on) => void save("coders", { loginShell: on })} />
        </Row>
      </GroupCard>
      <RunsCard />
      <HistoryCard />
    </SectionPage>
  );
}
