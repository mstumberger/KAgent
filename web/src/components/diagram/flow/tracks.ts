// The horizontal pieces between two layers. Every bent line gets a track of its own, in the order that crosses least, and no two lines
// lie on each other: where one comes down at the place where another goes on, the first has to bend above the second.

/** One bend of a line: down at `x1` to its track, along it, and down at `x2`. Track 1 is the highest. `then`: the line's second bend. */
export interface Bend { x1: number; x2: number; track: number; then?: Bend }

/** Two vertical pieces closer than this would look like one. */
const NEAR = 6;
/** Two lines share a track when this much is free between them. */
const APART = 8;

const within = (x: number, b: Bend, room: number) => x > Math.min(b.x1, b.x2) - room && x < Math.max(b.x1, b.x2) + room;
/** `a` comes down where `b` goes on, or both are one line and `a` is its first bend. */
const mustBeAbove = (a: Bend, b: Bend) => a.then === b || (a !== b && b.then !== a && Math.abs(a.x1 - b.x2) < NEAR);
/** The crossings when `a` is above `b`. */
const price = (a: Bend, b: Bend) => (within(b.x1, a, 5) ? 1 : 0) + (within(a.x2, b, 5) ? 1 : 0);

/** The bends that go in a circle ("each must be above the next"), or stand between two circles. */
function circles(bends: Bend[]): Bend[] {
  let left = bends;
  for (;;) {
    const rest = left.filter((b) => left.some((a) => mustBeAbove(a, b)) && left.some((a) => mustBeAbove(b, a)));
    if (rest.length === left.length) return rest;
    left = rest;
  }
}

/** A place where no line goes down, a little before the end of `b`: most of the line then stays on one track. */
function freePlace(b: Bend, taken: number[]): number {
  const step = Math.min(16, Math.abs(b.x2 - b.x1) / 2);
  const near = Math.round(b.x2 - Math.sign(b.x2 - b.x1) * step);
  for (let d = 0; ; d++) for (const x of [near + d, near - d]) if (taken.every((t) => Math.abs(t - x) >= NEAR)) return x;
}

/** The bends of each line `[x1, x2]` (none when it is straight, two when it had to give way) and the number of tracks. */
export function bendLines(lines: { x1: number; x2: number }[]): { bends: Bend[][]; tracks: number } {
  const bends = lines.map(({ x1, x2 }): Bend[] => (x1 === x2 ? [] : [{ x1, x2, track: 0 }]));
  const taken = lines.flatMap(({ x1, x2 }) => [x1, x2]);
  // two bends with a free place between them take a line out of its circle: nothing else goes down there
  for (let circle = circles(bends.flat()); circle.length; circle = circles(bends.flat())) {
    const own = bends.findIndex((b) => b.includes(circle[0]));
    const { x1, x2 } = circle[0];
    const x = freePlace(circle[0], taken);
    taken.push(x);
    const second = { x1: x, x2, track: 0 };
    bends[own] = [{ x1, x2: x, track: 0, then: second }, second];
  }

  const waiting = new Set(bends.flat());
  const placed: Bend[] = [];
  while (waiting.size) {
    let next: Bend | null = null;
    let least = Infinity;
    for (const b of waiting) {
      let sum = 0;
      let free = true;
      for (const other of waiting) {
        if (other === b) continue;
        if (mustBeAbove(other, b)) free = false;
        sum += Math.max(0, price(b, other) - price(other, b));
      }
      if (free && sum < least) {
        least = sum;
        next = b;
      }
    }
    const b = next!; // there is always one: no circle is left
    waiting.delete(b);
    b.track = 1 + Math.max(0, ...placed.filter((p) => within(p.x1, b, APART) || within(p.x2, b, APART) || within(b.x1, p, APART)).map((p) => p.track));
    placed.push(b);
  }
  return { bends, tracks: Math.max(0, ...placed.map((b) => b.track)) };
}
