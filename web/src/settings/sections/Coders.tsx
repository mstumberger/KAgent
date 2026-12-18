// Coding agents (coders.md section 5): each tool with its state (installed with its version, not installed with the link to
// install it, not supported), the profiles (shipped, read-only, and the owner's own with their editor), and the time limit, the
// start cap and the binaries. No switch here skips a tool's own permission checks: that is a field of a profile the owner makes
// and confirms in words (coders.md section 3.1).
import { useCallback, useEffect, useState, type FormEvent } from "react";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { Badge, EmptyState, Field, GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";
import { codersApi, type CoderProfileView, type CoderTestResult, type CoderToolView, type CodersSettings, type CodersView, type ToolStateWord } from "../coders/api";
import ProfileEditor, { type EditorStart } from "../coders/ProfileEditor";
import DeskCard from "../coders/DeskCard";
import HistoryCard from "../coders/HistoryCard";
import ResearchCard from "../coders/ResearchCard";
import ReviewCard from "../coders/ReviewCard";
import RunsCard from "../coders/RunsCard";
import SelfQueueCard from "../coders/SelfQueueCard";
import Select from "../Select";
import "../coders/coders.css";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

const WORDS: Record<ToolStateWord, { text: string; tone: "ok" | "neutral" | "warn" | "bad" }> = {
  installed: { text: "Installed", tone: "ok" },
  not_installed: { text: "Not installed", tone: "neutral" },
  not_supported: { text: "Not supported", tone: "warn" },
};

function ToolRow({ tool }: { tool: CoderToolView }) {
  const [result, setResult] = useState<CoderTestResult | null>(null);
  const [busy, setBusy] = useState<"" | "probe" | "run">("");
  const word = WORDS[tool.state];
  const test = async (run: boolean) => {
    setBusy(run ? "run" : "probe");
    setResult(null);
    try {
      setResult(await codersApi.test(tool.tool, run));
    } catch (e) {
      setResult({ tool: tool.tool, installed: tool.installed, ok: false, error: why(e) });
    } finally {
      setBusy("");
    }
  };
  return (
    <div className="cd-tool" data-tool={tool.tool} data-state={tool.state}>
      <div className="cd-tool-head">
        <span className="cd-tool-name">{tool.label}</span>
        <Badge tone={word.tone}>{word.text}</Badge>
      </div>
      <div className="cd-tool-facts">
        {tool.state === "installed" && (
          <>
            <span data-fact="version">{tool.version}</span>
            <span className="muted" data-fact="path">{tool.path}</span>
          </>
        )}
        {tool.state === "not_installed" && (
          <span>
            Not found.{" "}
            {tool.installLink && (
              <a href={tool.installLink} target="_blank" rel="noreferrer noopener" data-fact="link">
                How to install it
              </a>
            )}{" "}
            KAgent never installs a tool.
          </span>
        )}
        {tool.state === "not_supported" && (
          <>
            <span data-fact="version">{tool.version ?? tool.path}</span>
            <span data-fact="reason">This version is not supported: {tool.reason}. KAgent starts nothing it cannot be sure of.</span>
            {tool.installLink && (
              <a href={tool.installLink} target="_blank" rel="noreferrer noopener" data-fact="link">
                Update it
              </a>
            )}
          </>
        )}
      </div>
      <div className="cd-test">
        {tool.state === "installed" && (
          <>
            <button type="button" aria-label={`Check ${tool.label}`} disabled={busy !== ""} onClick={() => void test(false)}>
              Check
            </button>
            <button type="button" aria-label={`Test ${tool.label}`} title="Starts one short job and uses a little of your subscription" disabled={busy !== ""} onClick={() => void test(true)}>
              {busy === "run" ? "Testing..." : "Test"}
            </button>
          </>
        )}
      </div>
      {result && (
        <div className="cd-result" role="status" data-ok={String(result.ok ?? !result.error)}>
          {result.error ? `${result.ok === undefined ? "" : "The test failed: "}${result.error}` : result.reply !== undefined ? `It answered "${result.reply}" in ${result.seconds ?? 0} s.` : `Found ${result.version ?? ""}.`}
        </div>
      )}
    </div>
  );
}

export default function Coders({ title, description }: SectionProps) {
  const { save, busy } = useSettingPatch();
  const settings = useStore().state?.settings;
  const section = settings?.coders as CodersSettings | undefined;
  const [view, setView] = useState<CodersView | null>(null);
  const [loadError, setLoadError] = useState("");
  const [timeout, setTimeoutMin, timeoutDirty] = useDraft(String(section?.timeoutMin ?? 60));
  const [cap, setCap, capDirty] = useDraft(String(section?.launchesPerMinute ?? 6));
  const [profile, setProfile, profileDirty] = useDraft(section?.defaultProfile ?? "claude-edit");
  const [claude, setClaude, claudeDirty] = useDraft(section?.claudeBinary ?? "");
  const [agy, setAgy, agyDirty] = useDraft(section?.agyBinary ?? "");
  const [opencode, setOpencode, opencodeDirty] = useDraft(section?.opencodeBinary ?? "");
  const [codex, setCodex, codexDirty] = useDraft(section?.codexBinary ?? "");
  const [editor, setEditor] = useState<EditorStart | null>(null);
  const [armed, setArmed] = useState("");
  const [profileError, setProfileError] = useState("");
  const load = useCallback(() => {
    codersApi.list().then(
      (v) => {
        setView(v);
        setLoadError("");
      },
      (e: unknown) => setLoadError(why(e)),
    );
  }, []);
  useEffect(() => {
    load();
  }, [load]);
  const timeoutOk = Number.isInteger(Number(timeout)) && Number(timeout) >= 1 && Number(timeout) <= 1440;
  const capOk = Number.isInteger(Number(cap)) && Number(cap) >= 1 && Number(cap) <= 30;
  const binaryOk = (v: string) => v === "" || v.startsWith("/");
  const dirty = timeoutDirty || capDirty || profileDirty || claudeDirty || agyDirty || opencodeDirty || codexDirty;
  const valid = timeoutOk && capOk && binaryOk(claude) && binaryOk(agy) && binaryOk(opencode) && binaryOk(codex);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!dirty || !valid) return;
    void save("coders", { defaultProfile: profile, timeoutMin: Number(timeout), launchesPerMinute: Number(cap), claudeBinary: claude.trim(), agyBinary: agy.trim(), opencodeBinary: opencode.trim(), codexBinary: codex.trim() }).then(load);
  };
  const remove = async (p: CoderProfileView) => {
    if (armed !== p.name) {
      setArmed(p.name);
      return;
    }
    setArmed("");
    setProfileError("");
    try {
      await codersApi.remove(p.name);
      load();
    } catch (e) {
      setProfileError(why(e));
    }
  };
  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Tools" description="The programs KAgent can hand a programming job to. Each is run through its own command, in a folder of one of your projects, and logs in as it does in your terminal.">
        {loadError && <p className="sb-error" role="alert">{loadError}</p>}
        {view === null && !loadError && <p className="hint">Looking for the tools...</p>}
        <div className="cd-tools" aria-label="Coding tools">
          {view?.tools.map((t) => (
            <ToolRow key={t.tool} tool={t} />
          ))}
        </div>
      </GroupCard>
      <GroupCard title="Profiles" description="What a run may do. A run asks you the first time in each conversation, and every time from voice. The shipped profiles cannot be changed: duplicate one to make your own.">
        {view && view.profiles.length === 0 && <EmptyState title="No profile" hint="A tool that is not installed has no profile here." />}
        {view && view.profiles.length > 0 && (
          <table className="cd-profiles" aria-label="Coding profiles">
            <thead>
              <tr>
                <th>Name</th>
                <th>Tool</th>
                <th>May</th>
                <th>Description</th>
                <th>
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {view.profiles.map((p) => (
                <tr key={p.name} data-profile={p.name} data-source={p.source}>
                  <td>
                    {p.name} {p.builtIn ? <Badge tone="neutral">built-in</Badge> : <Badge tone="accent">yours</Badge>} {p.skipPermissions && <Badge tone="bad">skips the tool's checks</Badge>}
                  </td>
                  <td>{p.tool}</td>
                  <td>{p.mode === "plan" ? "read and answer" : "edit files, run tests"}</td>
                  <td>{p.description}</td>
                  <td>
                    <div className="cd-actions">
                      {!p.builtIn && (
                        <button type="button" aria-label={`Edit ${p.name}`} onClick={() => setEditor({ kind: "edit", from: p })}>
                          Edit
                        </button>
                      )}
                      <button type="button" aria-label={`Duplicate ${p.name}`} onClick={() => setEditor({ kind: "copy", from: p })}>
                        Duplicate
                      </button>
                      {!p.builtIn && (
                        <button type="button" aria-label={`Delete ${p.name}`} data-armed={String(armed === p.name)} onClick={() => void remove(p)} onBlur={() => setArmed("")}>
                          {armed === p.name ? "Really delete" : "Delete"}
                        </button>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {profileError && <p className="sb-error" role="alert" data-error="delete">{profileError}</p>}
        {view?.invalid.map((i) => (
          <p key={i.file} className="cd-invalid" data-invalid={i.file}>
            {i.file} is not used: {i.reason}
          </p>
        ))}
        {view && !editor && (
          <div className="row">
            <button type="button" onClick={() => setEditor({ kind: "new" })}>
              New profile
            </button>
          </div>
        )}
        {view && editor && (
          <ProfileEditor
            key={`${editor.kind}:${editor.from?.name ?? ""}`}
            view={view}
            start={editor}
            onDone={(changed) => {
              setEditor(null);
              if (changed) load();
            }}
          />
        )}
      </GroupCard>
      <GroupCard title="Limits" description="One form for the rows below. A run that goes on longer than the time limit is stopped and reported as failed.">
        <form className="ui-form" onSubmit={submit}>
          <Field label="Default profile" hint="Used when a call names none.">
            <Select aria-label="Default profile" value={profile} disabled={!settings} onChange={(e) => setProfile(e.target.value)}>
              {[...new Set([profile, ...(view?.profiles.map((p) => p.name) ?? [])])].map((n) => (
                <option key={n} value={n}>
                  {n}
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
        <Row label="Login shell" hint="Run the tool through your login shell, as in your terminal. Turn it on if the Test says the tool is not logged in but it is in a terminal.">
          <Toggle checked={section?.loginShell ?? false} label="Login shell" disabled={!settings || busy} onChange={(on) => void save("coders", { loginShell: on })} />
        </Row>
      </GroupCard>
      <RunsCard />
      <HistoryCard />
      <ResearchCard />
      <DeskCard />
      <ReviewCard />
      <SelfQueueCard />
    </SectionPage>
  );
}
