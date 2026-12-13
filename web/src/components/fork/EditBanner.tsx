// "Editing a message" above the composer, with the way out (fork.md section 4). Shown only in the conversation being edited.
import { useEditing, stopEdit } from "./edit";
import "./fork.css";

export default function EditBanner({ sessionId, onCancel }: { sessionId: string | null; onCancel: () => void }) {
  const editing = useEditing();
  if (!editing || editing.session !== sessionId) return null;
  return (
    <div className="edit-banner" role="status" data-testid="edit-banner">
      <span>Editing a message. Send continues from there in a new conversation; this one stays as it is.</span>
      <button
        type="button"
        onClick={() => {
          stopEdit();
          onCancel();
        }}
      >
        Cancel
      </button>
    </div>
  );
}
