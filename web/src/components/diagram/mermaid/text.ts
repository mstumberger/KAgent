// The texts of a Mermaid source (docs/specs/diagrams.md section 12.5): entities decoded once, a line break a space, any other tag
// stays text. The limits are not checked here: the result goes through the page's own checks.

/** Control characters and direction overrides, which the daemon refuses too. Tabs and line ends are handled before. */
const REFUSED = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/;
const NAMED: Record<string, string> = { quot: '"', amp: "&", lt: "<", gt: ">", apos: "'", nbsp: " " };
const BREAK = /<br ?\/?>/gi;
/** `#35;`, `#quot;`, `&amp;`, `&#35;`. */
const ENTITY = /(&#|#|&)([a-z]{2,6}|[0-9]{1,7});/g;

export const refused = (raw: string) => REFUSED.test(raw);

/** The text as it is drawn, or `null` when it holds what may not be drawn. */
export function decode(raw: string): string | null {
  let bad = false;
  const out = raw.replace(BREAK, " ").replace(ENTITY, (all, lead: string, body: string) => {
    if (body[0] >= "a") return Object.hasOwn(NAMED, body) ? NAMED[body] : all;
    if (lead === "&") return all;
    const code = Number(body);
    if (code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff) || REFUSED.test(String.fromCodePoint(code)) || code < 32) bad = true;
    return bad ? "" : String.fromCodePoint(code);
  });
  return bad ? null : out.replace(/\s+/g, " ").trim();
}

/** A text without the quotes round it. */
export function unquote(text: string): string {
  const t = text.trim();
  return t.length >= 2 && t.startsWith('"') && t.endsWith('"') ? t.slice(1, -1) : t;
}

export const length = (text: string) => [...text].length;
