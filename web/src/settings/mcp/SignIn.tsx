// The sign-in of a server at an address (mcp-client.md section 9): its state, Sign in, the confirmation with both origins in full, the
// client typed by hand, waiting for the browser with Cancel, Sign out. The daemon never opens a browser: this page does, with window.open,
// as Settings -> Calendar does. No token is ever in the view.
import { useState } from "react";
import { mcpApi, type McpServer, type SignInStep } from "./api";

type Asked = Extract<SignInStep, { step: "confirm" }> | Extract<SignInStep, { step: "client" }>;

function why(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function clock(unix: number): string {
  return new Date(unix * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
}

export function stateLine(server: McpServer): string {
  const o = server.oauth;
  if (!o) return "";
  if (o.state === "waiting") return `Waiting for the browser${o.endsAt ? ` (until ${clock(o.endsAt)})` : ""}...`;
  if (o.state === "signed-in") return `Signed in${o.until ? ` until ${clock(o.until)}` : ""}${o.renews ? "; it renews itself" : ""}${o.authOrigin ? ` at ${o.authOrigin}` : ""}.`;
  return o.again ? "Sign in again: the sign-in ended." : "Not signed in: the server asks you to sign in.";
}

export default function SignIn({ server, busy, onChanged }: { server: McpServer; busy: boolean; onChanged: () => void }) {
  const [asked, setAsked] = useState<Asked | null>(null);
  const [local, setLocal] = useState(false);
  const [clientId, setClientId] = useState("");
  const [secret, setSecret] = useState("");
  const [working, setWorking] = useState(false);
  const [note, setNote] = useState("");
  const [error, setError] = useState("");
  const o = server.oauth;
  if (!o) return null;
  const name = server.name;

  const waitForBrowser = async () => {
    setNote("Waiting for the browser... finish the sign-in there.");
    for (;;) {
      const end = await mcpApi.signInWait(name, 30);
      if (end.state === "waiting") continue;
      setNote(end.state === "signed-in" ? "Signed in." : end.state === "cancelled" ? "Cancelled." : "");
      if (end.state === "failed" || end.state === "timed-out") setError(end.error ?? "The sign-in did not finish.");
      return;
    }
  };

  const go = async (approve?: { origins: string[]; local: boolean }) => {
    setWorking(true);
    setError("");
    setNote("");
    try {
      const step = await mcpApi.signInStart(name, approve);
      if (step.step === "browser") {
        setAsked(null);
        window.open(step.url, "_blank", "noopener");
        onChanged();
        await waitForBrowser();
      } else {
        setLocal(false);
        setAsked(step);
      }
    } catch (e) {
      setError(why(e));
    } finally {
      setWorking(false);
      onChanged();
    }
  };

  const act = async (run: () => Promise<unknown>, done: string) => {
    setWorking(true);
    setError("");
    try {
      await run();
      setNote(done);
    } catch (e) {
      setError(why(e));
    } finally {
      setWorking(false);
      onChanged();
    }
  };

  const off = busy || working;
  return (
    <div className="mcp-signin" data-signin={o.state}>
      <div className="mcp-signin-head">
        <span className="hint" data-signin-line>
          {stateLine(server)}
        </span>
        <div className="mcp-actions">
          {o.state === "waiting" ? (
            <button type="button" disabled={busy} onClick={() => void act(() => mcpApi.signInCancel(name), "Cancelled.")}>
              Cancel
            </button>
          ) : (
            <button type="button" className={o.state === "signed-in" ? "" : "primary"} disabled={off} onClick={() => void go()}>
              {o.state === "signed-in" ? "Sign in again" : o.again ? "Sign in again" : "Sign in"}
            </button>
          )}
          {o.state === "signed-in" && (
            <button type="button" disabled={off} onClick={() => void act(() => mcpApi.signOut(name), "Signed out.")}>
              Sign out
            </button>
          )}
        </div>
      </div>
      {o.scopes.length > 0 && <div className="hint">Scopes: {o.scopes.join(" ")}</div>}
      {asked?.step === "confirm" && (
        <div className="mcp-signin-ask" role="dialog" aria-label="Confirm the sign-in">
          <p data-confirm-sentence>{asked.sentence}</p>
          <dl className="mcp-origins">
            <dt>This server</dt>
            <dd className="hk-mono">{asked.mcpOrigin}</dd>
            <dt>Sign in at</dt>
            <dd className="hk-mono">{asked.authOrigin}</dd>
            {asked.tokenOrigin && (
              <>
                <dt>Tokens from</dt>
                <dd className="hk-mono">{asked.tokenOrigin}</dd>
              </>
            )}
            {asked.origins
              .filter((x) => x !== asked.authOrigin && x !== asked.tokenOrigin && x !== asked.mcpOrigin)
              .map((x) => (
                <span key={x} style={{ display: "contents" }}>
                  <dt>Also asked</dt>
                  <dd className="hk-mono">{x}</dd>
                </span>
              ))}
          </dl>
          {asked.scopes.length > 0 && <p className="hint">It asks for: {asked.scopes.join(" ")}</p>}
          {asked.localHosts.length > 0 && (
            <label className="chip" style={{ alignSelf: "flex-start" }}>
              <input type="checkbox" checked={local} aria-label="The sign-in server is on my network" onChange={(e) => setLocal(e.target.checked)} /> {asked.localHosts.join(", ")} is on my network
            </label>
          )}
          <p className="hint">Say yes only if you expected to sign in there. KAgent remembers your yes for this server and these addresses only.</p>
          <div className="mcp-actions" style={{ marginLeft: 0 }}>
            <button type="button" className="primary" disabled={off} onClick={() => void go({ origins: asked.origins, local })}>
              Yes, open the browser
            </button>
            <button type="button" disabled={off} onClick={() => setAsked(null)}>
              No
            </button>
          </div>
        </div>
      )}
      {asked?.step === "client" && (
        <div className="mcp-signin-ask" role="dialog" aria-label="Your client at the sign-in server">
          <p>
            The sign-in server at <span className="hk-mono">{asked.authOrigin}</span> does not register KAgent by itself. Register a client there by hand with this redirect address, then type its client id:
          </p>
          <code className="mcp-cmd" data-redirect>
            {asked.redirect}
          </code>
          <label className="ui-field">
            <span className="ui-field-label">Client id</span>
            <input className="hk-mono" value={clientId} aria-label="Client id" onChange={(e) => setClientId(e.target.value)} />
          </label>
          <label className="ui-field">
            <span className="ui-field-label">Client secret (if it gave one)</span>
            <input className="hk-mono" type="password" autoComplete="off" value={secret} aria-label="Client secret" onChange={(e) => setSecret(e.target.value)} />
          </label>
          <div className="mcp-actions" style={{ marginLeft: 0 }}>
            <button
              type="button"
              className="primary"
              disabled={off || !clientId.trim()}
              onClick={() =>
                void (async () => {
                  try {
                    await mcpApi.signInClient(name, clientId.trim(), secret);
                    setSecret("");
                    await go();
                  } catch (e) {
                    setError(why(e));
                  }
                })()
              }
            >
              Save and sign in
            </button>
            <button type="button" disabled={off} onClick={() => setAsked(null)}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {note && (
        <p className="mcp-test" role="status">
          {note}
        </p>
      )}
      {error && (
        <p className="mcp-error" role="alert" data-signin-error>
          {error}
        </p>
      )}
    </div>
  );
}
