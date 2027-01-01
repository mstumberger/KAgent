// Text measured without a browser (the layout is pure): the drawing uses a monospace font, so a width is a count of cells.
// A wide character (CJK, emoji) takes two cells; an estimate on the safe side only leaves room.

/** The width of one cell at the drawing's 12 px monospace font, a little over the font's own (0.6 em). */
export const CELL = 7.3;
/** The height of one line of a label. */
export const LINE = 15;

const WIDE = /[ᄀ-ᅟ⺀-꓏가-힣豈-﫿︐-︯＀-｠￠-￦\u{1f000}-\u{1faff}\u{20000}-\u{3fffd}]/u;

const cellsOfChar = (c: string) => (WIDE.test(c) ? 2 : 1);

export function cells(text: string): number {
  let n = 0;
  for (const c of text) n += cellsOfChar(c);
  return n;
}

export const widthOf = (text: string) => cells(text) * CELL;

/** `text` in lines of at most `per` cells: at spaces where it can, inside a word that is longer than a line. */
export function wrap(text: string, per: number): string[] {
  const room = Math.max(2, Math.floor(per));
  const lines: string[] = [];
  let line = "";
  for (const word of text.split(/\s+/).filter(Boolean)) {
    const joined = line ? `${line} ${word}` : word;
    if (cells(joined) <= room) {
      line = joined;
      continue;
    }
    if (line) lines.push(line);
    line = "";
    for (const c of word) {
      if (cells(line) + cellsOfChar(c) > room) {
        lines.push(line);
        line = "";
      }
      line += c;
    }
  }
  if (line) lines.push(line);
  return lines;
}

/** The narrowest line, from `least` cells up, in which `text` takes at most `lines` lines. */
export function fit(text: string, least: number, lines: number): number {
  let per = Math.max(least, Math.ceil(cells(text) / lines));
  while (wrap(text, per).length > lines) per++;
  return per;
}
