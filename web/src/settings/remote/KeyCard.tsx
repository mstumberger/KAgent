// The Gateway key (remote.md section 6.1): issue one, or revoke it behind a question. The key itself is in no answer and on no page.
import { useRef, useState } from "react";
import { Confirm, GroupCard, Row } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { reason, remoteApi, when, type RemoteView } from "./api";

export default function KeyCard({ view, reload }: { view: RemoteView; reload: () => void }) {
  const { report } = useSettingPatch();
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const working = useRef(false);
  const button = useRef<HTMLButtonElement>(null);
  const { issued, issuedAt } = view.key;

  const act = async (what: () => Promise<unknown>, done: string) => {
    if (working.current) return;
    working.current = true;
    setError(null);
    try {
      await what();
      report(done);
    } catch (e) {
      setError(reason(e));
    } finally {
      working.current = false;
      reload();
      button.current?.focus();
    }
  };

  const close = () => {
    setAsking(false);
    button.current?.focus();
  };

  return (
    <GroupCard title="Gateway key" description="What the Gateway shows KAgent. It stays in a file on this machine and is shown nowhere.">
      <Row label={issued ? "A Gateway key is issued" : "No Gateway key yet"} hint={issued ? `Issued ${when(issuedAt)}.` : "Remote access needs one."}>
        <button ref={button} type="button" className={issued ? "danger" : "primary"} onClick={() => (issued ? setAsking(true) : void act(remoteApi.issueKey, "Gateway key issued"))}>
          {issued ? "Revoke the Gateway key" : "Issue a Gateway key"}
        </button>
      </Row>
      {error && (
        <p className="ui-inline-bad" role="alert">
          {error}
        </p>
      )}
      {asking && (
        <Confirm
          title="Revoke the Gateway key?"
          body="Every phone loses access at once. The paired devices stay listed and work again after a new key is issued."
          confirmLabel="Revoke the Gateway key"
          danger
          onConfirm={() => {
            setAsking(false);
            void act(remoteApi.revokeKey, "Gateway key revoked");
          }}
          onCancel={close}
        />
      )}
    </GroupCard>
  );
}
