// The changes of an edited diagram in words (diagrams.md section 13.5): in the confirmation and in the owner's message.
export default function ChangeList({ changes }: { changes: { text: string; under?: string[] }[] }) {
  return (
    <ul className="dg-changes">
      {changes.map((c, i) => (
        <li key={i}>
          {c.text}
          {c.under?.length ? (
            <ul>
              {c.under.map((u, j) => (
                <li key={j}>{u}</li>
              ))}
            </ul>
          ) : null}
        </li>
      ))}
    </ul>
  );
}
