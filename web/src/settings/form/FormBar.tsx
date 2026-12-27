// The end of a card with typed values (ui-settings.md section 27, R10): Save, Discard and "Not saved yet". Save is a submit
// button, so Enter in a field of the `<form className="ui-form">` around it saves too.
import type { useCardForm } from "../useCardForm";

export default function FormBar({ form, label = "Save" }: { form: Pick<ReturnType<typeof useCardForm>, "dirty" | "problems" | "busy" | "submit" | "discard">; label?: string }) {
  const off = !form.dirty || form.busy || Object.keys(form.problems).length > 0;
  return (
    <div className="ui-form-bar">
      <button
        type="submit"
        className="primary"
        disabled={off}
        onClick={(e) => {
          e.preventDefault();
          form.submit();
        }}
      >
        {label}
      </button>
      <button type="button" disabled={!form.dirty || form.busy} onClick={form.discard}>
        Discard
      </button>
      {form.dirty && <span className="hint">Not saved yet</span>}
    </div>
  );
}
