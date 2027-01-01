// An id the page's checks accept for every id of the source: its own where it may stay, else `n1`, `n2`, ... that no other has.
const ID = /^[A-Za-z0-9._-]{1,40}$/;

export function idsFor(names: readonly string[]): Map<string, string> {
  const taken = new Set(names.filter((n) => ID.test(n)));
  let next = 1;
  return new Map(
    names.map((name) => {
      if (ID.test(name)) return [name, name];
      while (taken.has(`n${next}`)) next++;
      return [name, `n${next++}`];
    }),
  );
}
