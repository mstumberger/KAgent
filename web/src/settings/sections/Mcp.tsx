// Settings -> MCP servers (mcp-client.md section 7): the programs whose tools the agent may use. Adding one runs a command, so this
// page is the only place that does it; the agent cannot.
import { useEffect, useState } from "react";
import type { SectionProps } from "../registry";
import { Confirm, EmptyState, GroupCard, Row, SectionPage, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { mcpApi, type BulkWhich, type CodeGraphView, type McpView, type NewRemote, type NewServer } from "../mcp/api";
import CodeGraphCard from "../mcp/CodeGraphCard";
import AddRemote from "../mcp/AddRemote";
import AddServer from "../mcp/AddServer";
import Paste from "../mcp/Paste";
import ServerCard from "../mcp/ServerCard";
import "../mcp/mcp.css";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function Mcp({ title, description }: SectionProps) {
  const { report } = useSettingPatch();
  const [view, setView] = useState<McpView | null>(null);
  const [graph, setGraph] = useState<CodeGraphView | null>(null);
  const [loadError, setLoadError] = useState("");
  const [round, setRound] = useState(0);
  const [adding, setAdding] = useState(false);
  const [kind, setKind] = useState<"program" | "address" | "paste">("program");
  const [working, setWorking] = useState(false);
  const [serverError, setServerError] = useState<string | undefined>(undefined);
  const [confirm, setConfirm] = useState<string | null>(null);

  // Read on opening, after a change made here, and while a server starts or the page is open (its state moves by itself).
  useEffect(() => {
    let open = true;
    const read = () =>
      mcpApi.view().then(
        (next) => {
          if (open) {
            setView(next);
            setLoadError("");
          }
        },
        (e: unknown) => {
          if (open) setLoadError(why(e));
        },
      );
    const readGraph = () =>
      mcpApi.codeGraph().then(
        (next) => {
          if (open) setGraph(next);
        },
        () => {
          // The card says nothing new; the servers' error line covers a daemon that does not answer.
        },
      );
    void read();
    void readGraph();
    const timer = setInterval(() => {
      void read();
      void readGraph();
    }, 3000);
    return () => {
      open = false;
      clearInterval(timer);
    };
  }, [round]);

  const act = async (what: string, run: () => Promise<string>): Promise<string | null> => {
    setWorking(true);
    try {
      report(await run());
      return null;
    } catch (e) {
      report(`${what} failed: ${why(e)}`, true);
      return why(e);
    } finally {
      setWorking(false);
      setRound((n) => n + 1);
    }
  };
  const add = async (server: NewServer | NewRemote) => {
    setServerError(undefined);
    const failed = await act("Adding", async () => {
      await mcpApi.add(server);
      return `Added ${server.name}`;
    });
    if (failed === null) setAdding(false);
    else setServerError(failed);
  };
  const pasted = async (text: string, rename: Record<string, string>): Promise<string | null> => {
    const failed = await act("Adding", async () => {
      const r = await mcpApi.pasteConfirm(text, rename);
      return `Added ${r.added.join(", ")}`;
    });
    if (failed === null) setAdding(false);
    return failed;
  };
  const remove = async () => {
    const name = confirm;
    setConfirm(null);
    if (!name) return;
    await act(`Removing ${name}`, async () => {
      await mcpApi.remove(name);
      return `Removed ${name}`;
    });
  };

  const servers = view?.servers ?? [];
  return (
    <SectionPage
      title={title}
      description={description}
      actions={
        <button className="primary" type="button" disabled={adding} onClick={() => { setKind("program"); setAdding(true); }}>
          Add a server
        </button>
      }
    >
      <p className="mcp-warning" role="note">
        An MCP server is a program that runs on this computer with your user's rights, or one at an address that you give a token. What it says about its tools, and what it returns, is untrusted text: KAgent shows it to the model marked as data, and every call goes through the same permission checks as a built-in tool. A tool is treated as changing things until you mark it read-only.
      </p>
      <GroupCard>
        <Row label="Use MCP servers" hint="Off: no server runs and no tool is offered. The agent cannot change this.">
          <Toggle
            checked={view?.enabled ?? true}
            disabled={working || !view}
            title="Use MCP servers"
            onChange={(on) => void act("Saving", async () => {
              await mcpApi.setMaster(on);
              return on ? "MCP servers on" : "MCP servers off";
            })}
          />
        </Row>
      </GroupCard>
      {view?.error && (
        <p className="mcp-error" role="alert">
          mcp.json cannot be read, so every server is off: {view.error}
        </p>
      )}
      {adding && (
        <GroupCard title="Add a server">
          <div className="mcp-tabs" role="group" aria-label="What to add">
            {(
              [
                ["program", "A program on this machine"],
                ["address", "A server at an address"],
                ["paste", "Paste a config"],
              ] as const
            ).map(([k, label]) => (
              <button key={k} type="button" aria-pressed={kind === k} onClick={() => { setKind(k); setServerError(undefined); }}>
                {label}
              </button>
            ))}
          </div>
          {kind === "program" && <AddServer busy={working} serverError={serverError} onCancel={() => setAdding(false)} onAdd={(s) => void add(s)} />}
          {kind === "address" && <AddRemote busy={working} serverError={serverError} onCancel={() => setAdding(false)} onAdd={(s) => void add(s)} />}
          {kind === "paste" && <Paste busy={working} onCancel={() => setAdding(false)} onConfirm={pasted} />}
        </GroupCard>
      )}
      {!adding && servers.length === 0 && view && (
        <EmptyState
          title="No MCP servers"
          hint="An MCP server gives the agent more tools: files of a project, a tracker, a database. KAgent starts it as a local command, or connects to it at an address with a token."
          actions={
            <button className="primary" type="button" onClick={() => setAdding(true)}>
              Add a server
            </button>
          }
        />
      )}
      {servers.map((s) => (
        <ServerCard
          key={s.name}
          server={s}
          busy={working}
          onEnabled={(on) => void act(`Switching ${s.name}`, async () => {
            await mcpApi.setEnabled(s.name, on);
            return on ? `Switched on ${s.name}` : `Switched off ${s.name}`;
          })}
          onRestart={() => void act(`Restarting ${s.name}`, async () => {
            const r = await mcpApi.restart(s.name);
            if (!r.ok) throw new Error(r.error ?? "it did not start");
            return `Restarted ${s.name}`;
          })}
          onBulkList={async (which: BulkWhich) => (await mcpApi.bulk(s.name, which, true)).changed}
          onBulkApply={async (which: BulkWhich) => {
            await act(`Switching on tools of ${s.name}`, async () => {
              const r = await mcpApi.bulk(s.name, which, false);
              return `Switched on ${r.changed.length} tools of ${s.name}`;
            });
          }}
          onRemove={() => setConfirm(s.name)}
          onChanged={() => setRound((n) => n + 1)}
          onTool={(tool, body) => void act(`Changing ${tool}`, async () => {
            await mcpApi.setTool(s.name, tool, body);
            return `Saved ${tool}`;
          })}
        />
      ))}
      <CodeGraphCard
        view={graph}
        busy={working}
        onSave={(patch, done) => void act("Saving the code graph", async () => {
          await mcpApi.setCodeGraph(patch);
          return done;
        })}
      />
      {loadError && (
        <p className="mcp-error" role="alert">
          {loadError}
        </p>
      )}
      {confirm && <Confirm body={`${confirm} stops and is removed with the values of its variables. Its tools are no longer offered.`} confirmLabel="Remove" danger onCancel={() => setConfirm(null)} onConfirm={() => void remove()} title="Remove this server?" />}
    </SectionPage>
  );
}
