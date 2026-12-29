// Coding agents (coders.md section 5): each tool with its state (installed with its version, not installed with the link to
// install it, not supported) and the profiles (shipped, read-only, and the owner's own with their editor). The limits, worktrees
// and history, the ticket plans and the reviews are the other pages. No switch skips a tool's own permission checks: that is a
// field of a profile the owner makes and confirms in words (coders.md section 3.1).
import { useState } from "react";
import { useStore } from "../../store";
import type { SectionProps } from "../registry";
import { Badge, EmptyState, GroupCard, SectionPage } from "../ui";
import { codersApi, type CoderProfileView, type CoderTestResult, type CoderToolView, type ToolStateWord } from "../coders/api";
import ProfileEditor, { type EditorStart } from "../coders/ProfileEditor";
import { useCoders } from "../coders/useCoders";
import CardState from "../form/CardState";
import LinkRow from "../parts/LinkRow";
import "../coders/coders.css";
import "../coders/tools.css";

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
  const settings = useStore().state?.settings;
  const coders = settings?.coders as { worktree?: boolean; research?: boolean } | undefined;
  // Both are on until the owner switches them off.
  const autoPlan = (settings?.desk as { autoPlan?: boolean } | undefined)?.autoPlan ?? true;
  const review = (settings?.review as { enabled?: boolean } | undefined)?.enabled ?? true;
  const selfQueue = (settings?.selfQueue as { enabled?: boolean } | undefined)?.enabled === true;
  const load = useCoders();
  const view = load.data;
  const [editor, setEditor] = useState<EditorStart | null>(null);
  const [armed, setArmed] = useState("");
  const [profileError, setProfileError] = useState("");
  const remove = async (p: CoderProfileView) => {
    if (armed !== p.name) {
      setArmed(p.name);
      return;
    }
    setArmed("");
    setProfileError("");
    try {
      await codersApi.remove(p.name);
      load.reload();
    } catch (e) {
      setProfileError(why(e));
    }
  };
  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Tools" description="The programs KAgent can hand a programming job to. Each is run through its own command, in a folder of one of your projects, and logs in as it does in your terminal.">
        {load.error ? <CardState load={load}>{null}</CardState> : view === null && <p className="hint">Looking for the tools...</p>}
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
              if (changed) load.reload();
            }}
          />
        )}
      </GroupCard>
      <LinkRow text={coders?.worktree === false ? "Own worktree for edit runs is off: they run in the project folder itself." : "Time limit, worktrees, notices and history."} linkLabel="Limits and worktrees" section="coder-limits" />
      <LinkRow
        text={`${autoPlan ? "Plan at once is on: a ready ticket is planned by Claude Code and uses your subscription." : "Plan at once is off: a ready ticket waits for its Plan button."} ${selfQueue ? "The self queue is on: on the weekend it spends your Claude Code subscription while you are away." : "The self queue is off."}`}
        linkLabel="Ticket plans"
        section="ticket-plans"
      />
      <LinkRow
        text={`${(coders?.research ?? true) ? "Machine research by Claude Code is on: what it reads goes to Anthropic." : "Machine research is off."} ${review ? "The session review is allowed: on your word Claude Code reads finished sessions." : "The session review is off."}`}
        linkLabel="Review and research"
        section="coder-review"
      />
    </SectionPage>
  );
}
