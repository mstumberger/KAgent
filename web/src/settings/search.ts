// The search of the settings menu (ui-settings.md section 22): a pure filter over what a page is called and
// about. Case and accents do not count, and every word typed must be found.
export interface Searchable {
  title: string;
  parentTitle?: string;
  description: string;
  keywords: string[];
}

const fold = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** The pages that match, those found by their title first, then by their parent, a keyword and the description. */
export function searchPages<T extends Searchable>(query: string, pages: T[]): T[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const rank = (p: T) => {
    const fields = [p.title, p.parentTitle ?? "", p.keywords.join(" "), p.description].map(fold);
    let seen = "";
    return fields.findIndex((field) => {
      seen = `${seen} ${field}`;
      return words.every((w) => seen.includes(w));
    });
  };
  return pages
    .map((page) => ({ page, at: rank(page) }))
    .filter((x) => x.at >= 0)
    .sort((a, b) => a.at - b.at)
    .map((x) => x.page);
}
