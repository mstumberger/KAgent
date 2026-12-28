import { useState } from "react";
import Advanced from "../src/settings/form/Advanced";
import CardIndex from "../src/settings/form/CardIndex";
import CardState from "../src/settings/form/CardState";
import { useLoad } from "../src/settings/useLoad";
import { Badge, Confirm, Field, GroupCard, Row, SectionPage, Toggle } from "../src/settings/ui";
import Select from "../src/settings/Select";
import { log } from "./fakes";
import FormCard from "./FormCard";
import ChoiceCard from "./ChoiceCard";
import PartsCard from "./PartsCard";
import DetailDemo from "./DetailDemo";

const TONES = ["neutral", "ok", "warn", "bad", "accent"] as const;

export default function Harness() {
  const [asking, setAsking] = useState(false);
  const [mode, setMode] = useState("a");
  const [detail, setDetail] = useState(false);
  const load = useLoad(() => (window.__loadFails === false ? Promise.resolve("loaded value") : Promise.reject(new Error("the daemon said no"))), []);

  if (detail) {
    return (
      <div data-testid="harness" className="settings">
        <DetailDemo onBack={() => setDetail(false)} />
      </div>
    );
  }
  return (
    <div data-testid="harness" className="settings">
      <SectionPage title="Harness" description="Every shared field, against fakes.">
        <CardIndex items={[{ id: "card-form", label: "Typed" }, { id: "card-choice", label: "Choices" }, { id: "card-last", label: "Last" }]} />
        <FormCard />
        <ChoiceCard />
        <GroupCard title="Fields and tones" id="card-tones">
          <Field label="Mode" hint="A field with a dropdown." group>
            <Select value={mode} onChange={(e) => setMode(e.target.value)}>
              <option value="a">First</option>
              <option value="b">Second</option>
            </Select>
          </Field>
          <Field label="Name" hint="A field with an input.">
            <input />
          </Field>
          <Row label="Plain switch" hint="A switch with no name of its own.">
            <Toggle checked={mode === "a"} onChange={() => setMode("b")} />
          </Row>
          <Row label="Plain list" hint="A list with no name of its own.">
            <Select value={mode} onChange={(e) => setMode(e.target.value)}>
              <option value="a">First</option>
              <option value="b">Second</option>
            </Select>
          </Row>
          <p className="hint" data-testid="hint">
            A hint inside a card.
          </p>
          <p className="ui-inline-bad" data-testid="bad">
            An inline error.
          </p>
          <div className="row">
            {TONES.map((t) => (
              <Badge key={t} tone={t}>
                {t}
              </Badge>
            ))}
          </div>
          <div className="row">
            <button type="button" data-testid="ask" onClick={() => setAsking(true)}>
              Ask first
            </button>
          </div>
          {asking && (
            <Confirm
              title="Remove it?"
              body="It is gone then."
              confirmLabel="Remove"
              danger
              onCancel={() => {
                setAsking(false);
                log("cancel");
              }}
              onConfirm={() => {
                setAsking(false);
                log("confirm");
              }}
            />
          )}
        </GroupCard>
        <PartsCard />
        <button type="button" data-testid="detail" onClick={() => setDetail(true)}>
          Open one
        </button>
        <GroupCard title="Last" id="card-last">
          <CardState load={load}>{load.data && <p data-testid="loaded">{load.data}</p>}</CardState>
          <Advanced label="More">
            <p>Folded text.</p>
          </Advanced>
          <div style={{ height: 900 }} />
        </GroupCard>
      </SectionPage>
    </div>
  );
}
