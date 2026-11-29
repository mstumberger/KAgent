// The form that adds a server (mcp-client.md section 7): the command, its arguments, the variables it gets, and the folder.
import { useState } from "react";
import { parseEnv, problemOf, type NewServer } from "./api";

export default function AddServer({ busy, serverError, onCancel, onAdd }: { busy: boolean; serverError?: string; onCancel: () => void; onAdd: (s: NewServer) => void }) {
  const [name, setName] = useState("");
  const [command, setCommand] = useState("");
  const [args, setArgs] = useState("");
  const [env, setEnv] = useState("");
  const [cwd, setCwd] = useState("");
  const [sure, setSure] = useState(false);
  const [shown, setShown] = useState(false);
  const problem = problemOf(name, command, env);
  const submit = () => {
    setShown(true);
    if (problem || !sure) return;
    onAdd({ name, command: command.trim(), args: args.split("\n").map((a) => a.trim()).filter(Boolean), env: parseEnv(env).env, cwd: cwd.trim() });
  };
  return (
    <div className="mcp-form">
      <p className="mcp-warning" role="note">
        This runs a program with your user's rights. It can read your files, use your network and do what you can do. Add only a command you trust. Its tools stay off until you read them below and switch them on.
      </p>
      <label className="ui-field">
        <span className="ui-field-label">Name</span>
        <input value={name} aria-label="Server name" onChange={(e) => setName(e.target.value)} />
        <span className="hint">Part of every tool name: mcp__name__tool.</span>
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Command</span>
        <input className="hk-mono" value={command} aria-label="Server command" onChange={(e) => setCommand(e.target.value)} />
        <span className="hint">A program name or an absolute path. No shell: the arguments are passed as they are.</span>
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Arguments</span>
        <textarea className="hk-mono" rows={3} value={args} aria-label="Server arguments" onChange={(e) => setArgs(e.target.value)} />
        <span className="hint">One argument a line.</span>
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Variables</span>
        <textarea className="hk-mono" rows={3} value={env} aria-label="Server variables" onChange={(e) => setEnv(e.target.value)} />
        <span className="hint">NAME=value, one a line. The server gets these and a short list of safe ones (PATH, HOME, the locale), never KAgent's own token or your model keys. The values are kept in a file only you can read and are never shown again.</span>
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Folder</span>
        <input className="hk-mono" value={cwd} aria-label="Server folder" placeholder="your home folder" onChange={(e) => setCwd(e.target.value)} />
      </label>
      <label className="chip" style={{ alignSelf: "flex-start" }}>
        <input type="checkbox" checked={sure} aria-label="I trust this command" onChange={(e) => setSure(e.target.checked)} /> I trust this command
      </label>
      {shown && problem && (
        <p className="mcp-error" role="alert">
          {problem}
        </p>
      )}
      {shown && !problem && !sure && (
        <p className="mcp-error" role="alert">
          Tick the box to say you trust it.
        </p>
      )}
      {serverError && (
        <p className="mcp-error" role="alert">
          {serverError}
        </p>
      )}
      <div className="mcp-actions" style={{ marginLeft: 0 }}>
        <button className="primary" type="button" disabled={busy} onClick={submit}>
          Add and start
        </button>
        <button type="button" disabled={busy} onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}
