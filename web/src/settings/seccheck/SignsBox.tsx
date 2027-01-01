// The attack signs of one server (security-checks.md section 19): the switch, the proxy box and what the last pass said. Everything
// shown is a fixed sentence or a count of the daemon.
import { Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import type { Target, WatchedServer } from "./api";
import { moment } from "./words";

interface Props {
  target: Target;
  watched: WatchedServer[];
  enabled: boolean;
  saving: boolean;
  onSigns: (patch: object) => Promise<unknown>;
}

export default function SignsBox({ target, watched, enabled, saving, onSigns }: Props) {
  const { error } = useSettingPatch();
  const mine = watched.find((s) => s.target === target.id);
  const others = watched.filter((s) => s.target !== target.id);
  const put = (servers: WatchedServer[]) => onSigns({ servers });
  const unread = !enabled ? "security checks are off" : target.proof.state !== "proven" ? "the ownership of this server is not proven" : "";
  const last = target.signs?.last;
  return (
    <div className="sc-signs">
      <Row
        label="Watch this server's logs for attack signs"
        hint="About every 5 minutes KAgent reads the new lines of its login log and web log over SSH, judges them on this computer and keeps none of them. It only alerts: nothing is blocked."
      >
        <Toggle title="Watch this server's logs for attack signs" checked={!!mine} disabled={saving} onChange={(on) => void put(on ? [...others, { target: target.id, behindProxy: false }] : others)} />
      </Row>
      {mine && (
        <>
          <Row label="This server is behind a proxy" hint="Behind a proxy the log holds the proxy's address: web rules are off, but for decoy paths.">
            <Toggle title="This server is behind a proxy" checked={mine.behindProxy} disabled={saving} onChange={(on) => void put([...others, { target: target.id, behindProxy: on }])} />
          </Row>
          <div role="status">
            {unread ? (
              <p className="hint">Not read: {unread}.</p>
            ) : !last ? (
              <p className="hint">No pass yet. The first one comes within a few minutes and judges nothing.</p>
            ) : (
              <>
                <p className="hint">
                  Last pass, {moment(last.at)}: {last.state}. Lines judged: {last.judged}, not understood: {last.unparsed}, events dropped: {last.dropped}.
                </p>
                {last.notes.length > 0 && (
                  <ul>
                    {last.notes.map((n) => (
                      <li key={n} className="hint">
                        {n}
                      </li>
                    ))}
                  </ul>
                )}
              </>
            )}
          </div>
        </>
      )}
      {error && (
        <p className="ui-inline-bad" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
