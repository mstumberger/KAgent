// Links to the cards of a long page (ui-settings.md section 27, R5). The address stays: the hash and the path are the router's.
export default function CardIndex({ items }: { items: { id: string; label: string }[] }) {
  const go = (id: string) => {
    const card = document.getElementById(id);
    const scroller = card?.closest<HTMLElement>(".ui-section-scroll");
    if (!card || !scroller) return;
    scroller.scrollTop += card.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
    const heading = card.querySelector<HTMLElement>("h3") ?? card;
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
  };
  return (
    <nav className="ui-card-index" aria-label="On this page">
      {items.map((i) => (
        <button type="button" key={i.id} onClick={() => go(i.id)}>
          {i.label}
        </button>
      ))}
    </nav>
  );
}
