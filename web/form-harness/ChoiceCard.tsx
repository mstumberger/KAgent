import { useState } from "react";
import CheckGroup from "../src/settings/form/CheckGroup";
import RadioCards from "../src/settings/form/RadioCards";
import { GroupCard, Row } from "../src/settings/ui";
import { log } from "./fakes";

export default function ChoiceCard() {
  const [groups, setGroups] = useState<string[]>(["files"]);
  const [look, setLook] = useState("light");
  return (
    <GroupCard title="Choices" id="card-choice">
      <Row label="Groups" hint="What may be used.">
        <CheckGroup
          label="Tool groups"
          value={groups}
          onChange={(v) => {
            setGroups(v);
            log("groups", v);
          }}
          options={[
            { value: "files", label: "Files" },
            { value: "web", label: "Web", hint: "Reads pages." },
          ]}
        />
      </Row>
      <Row label="Look" hint="Kept in this browser.">
        <RadioCards
          label="Look"
          value={look}
          onChange={(v) => {
            setLook(v);
            log("look", v);
          }}
          options={[
            { value: "light", label: "Light", hint: "For bright rooms." },
            { value: "dark", label: "Dark", hint: "For low light." },
          ]}
        />
      </Row>
    </GroupCard>
  );
}
