//! A pptx presentation as text (office-documents.md section 3.5): the slide list in `sldIdLst` order (never the file numbers), each asked
//! slide's text, its speaker notes and its comments. Layouts, masters, themes, charts, media and embedded objects are never read. External
//! targets are never resolved; macro and embedded parts are never inflated.

use std::collections::HashMap;

use super::office::xml_part;
use super::office_grid::Grid;
use super::office_lines::Page;
use super::office_pkg::{rels, rels_part_of, target, Limits, Notes, Rel, Target};
use super::office_pptx_text::{authors, comments, text_of, Mode};
use super::office_xlsx::asked_sections;
use super::office_zip::{Budget, Zip};
use super::pdf::ranges;
use super::xml_scan::{local_name, Event, Scanner, MAX_DEPTH};

const PRESENTATION: &str = "ppt/presentation.xml";
const COMMENT_AUTHORS: &str = "ppt/commentAuthors.xml";

/// The relationship ids of `sldId` in document order (`None`: a slide with no `r:id`), at most `limits.rels`.
fn slide_ids(xml: &str, limits: &Limits, notes: &mut Notes) -> Result<Vec<Option<String>>, String> {
    let (mut ids, mut over) = (Vec::new(), false);
    for event in Scanner::new(xml, MAX_DEPTH) {
        let Event::Start { name, attrs, .. } = event.map_err(|e| format!("{PRESENTATION}: {e}"))? else { continue };
        if local_name(name) == "sldId" {
            if ids.len() >= limits.rels {
                over = true;
            } else {
                ids.push(attrs.rel_id());
            }
        }
    }
    if over {
        notes.left_out.push(format!("slides past {} are not listed", limits.rels));
    }
    Ok(ids)
}

/// What a slide's reading needs.
struct Deck<'a> {
    zip: &'a Zip<'a>,
    limits: &'a Limits,
    budget: &'a mut Budget,
    notes: &'a mut Notes,
    rels: Vec<Rel>,
    /// The comment authors, read the first time a slide has comments.
    authors: Option<HashMap<String, String>>,
    /// Alternate blocks met in the slides read.
    alternates: usize,
}

/// Where a slide is, or what to say instead.
enum Slide {
    Part(String),
    Say(&'static str),
}

impl Deck<'_> {
    /// The relationships of `part`, if it has a rels part; external ones are counted.
    fn rels_of(&mut self, part: &str) -> Result<Vec<Rel>, String> {
        let name = rels_part_of(part);
        if !self.zip.has(&name) {
            return Ok(Vec::new());
        }
        match xml_part(self.zip, &name, self.budget)? {
            Some(xml) => rels(&xml, &name, self.limits, self.notes),
            None => Ok(Vec::new()),
        }
    }

    fn find(&self, id: Option<&String>) -> Slide {
        let Some(rel) = id.and_then(|id| self.rels.iter().find(|r| &r.id == id)) else { return Slide::Say("(not found in the file)") };
        // The type text is not confirmed in documentation: the suffix covers the transitional and the strict one.
        if !rel.kind.ends_with("/slide") {
            return Slide::Say("(not a slide: not read)");
        }
        match target(self.zip, PRESENTATION, rel) {
            Target::Part(p) => Slide::Part(p),
            Target::NotReadable => Slide::Say("(not read: not a slide)"),
            Target::External | Target::Missing => Slide::Say("(not found in the file)"),
        }
    }

    /// The comment authors by id, read once and lent to each slide's comments (never copied per slide).
    fn load_authors(&mut self) -> Result<(), String> {
        if self.authors.is_none() {
            let by_rel = self.rels.iter().find(|r| r.kind.ends_with("/commentAuthors")).map(|r| target(self.zip, PRESENTATION, r));
            let part = match by_rel {
                Some(Target::Part(p)) => Some(p),
                Some(_) => None,
                None => self.zip.find(COMMENT_AUTHORS).map(str::to_string),
            };
            let list = match part {
                Some(p) => match xml_part(self.zip, &p, self.budget)? {
                    Some(xml) => authors(&xml, &p, self.limits)?,
                    None => HashMap::new(),
                },
                None => HashMap::new(),
            };
            self.authors = Some(list);
        }
        Ok(())
    }

    /// One slide part: its text, its notes and comments. Also whether it is hidden.
    fn read_slide(&mut self, part: &str, xml: &str) -> Result<(Page, bool), String> {
        let limits = self.limits;
        let slide = text_of(xml, part, Mode::Slide, limits)?;
        self.alternates += slide.alternates;
        let mut page = Page::new(limits.output_chars, limits.cell_chars);
        page.text = slide.lines;
        // One notes part and one comments part per slide: a second relationship of the same kind is not read.
        let (mut seen_notes, mut seen_comments) = (false, false);
        for rel in self.rels_of(part)? {
            let Target::Part(p) = target(self.zip, part, &rel) else { continue };
            if rel.kind.ends_with("/notesSlide") && !seen_notes {
                seen_notes = true;
                if let Some(xml) = xml_part(self.zip, &p, self.budget)? {
                    let notes = text_of(&xml, &p, Mode::Notes, limits)?;
                    self.alternates += notes.alternates;
                    page.notes = notes.lines;
                }
            // The comments of a newer PowerPoint (`modernComment*.xml`) are another format: not read, said once in the header.
            } else if rel.kind.ends_with("/comments") && !seen_comments && !is_modern(&p) {
                seen_comments = true;
                if let Some(xml) = xml_part(self.zip, &p, self.budget)? {
                    self.load_authors()?;
                    let who = self.authors.take().unwrap_or_default();
                    let read = comments(&xml, &p, &who, limits, self.notes);
                    self.authors = Some(who);
                    page.comments = read?;
                }
            }
            if seen_notes && seen_comments {
                break;
            }
        }
        Ok((page, slide.hidden))
    }
}

fn is_modern(part: &str) -> bool {
    part.rsplit('/').next().is_some_and(|f| f.to_ascii_lowercase().starts_with("moderncomment"))
}

/// The text of the presentation in `zip` and its header's words (`presentation, 12 slides (1 hidden), 4 with notes`; the two counts are of the
/// slides read in this call). `pages`: the slides to read, by number.
pub fn read(zip: &Zip, limits: &Limits, pages: Option<&[u32]>, budget: &mut Budget, notes: &mut Notes) -> Result<(String, String), String> {
    let Some(xml) = xml_part(zip, PRESENTATION, budget)? else { return Ok(("presentation, 0 slides".into(), String::new())) };
    let ids = slide_ids(&xml, limits, notes)?;
    let total = ids.len();
    if zip.names().any(|n| n.to_ascii_lowercase().starts_with("ppt/comments/moderncomment")) {
        notes.left_out.push("comments of a newer PowerPoint: not read".into());
    }
    let mut deck = Deck { zip, limits, budget, notes, rels: Vec::new(), authors: None, alternates: 0 };
    deck.rels = deck.rels_of(PRESENTATION)?;
    let asked = asked_sections(pages, total, "presentation", "slides", limits.slides_per_call, deck.notes);
    let mut grid = Grid::new(limits);
    let (mut cut_at, mut hidden, mut with_notes) = (None, 0usize, 0usize);
    for (pos, &n) in asked.iter().enumerate() {
        let heading = |hidden: bool| format!("## Slide {n} of {total}{}", if hidden { " (hidden)" } else { "" });
        let label = format!("slide {n}");
        match deck.find(ids[n as usize - 1].as_ref()) {
            Slide::Say(line) => {
                grid.section(&heading(false), label);
                grid.line(line);
            }
            Slide::Part(part) => match xml_part(zip, &part, deck.budget)? {
                None => {
                    grid.section(&heading(false), label);
                    grid.line("(not read: the document's size limit)");
                }
                Some(xml) => {
                    let (page, is_hidden) = deck.read_slide(&part, &xml)?;
                    hidden += usize::from(is_hidden);
                    with_notes += usize::from(!page.notes.items.is_empty());
                    grid.section(&heading(is_hidden), label);
                    page.print(&mut grid);
                }
            },
        }
        if grid.stopped() {
            cut_at = Some(pos);
            break;
        }
    }
    if deck.alternates > 0 {
        deck.notes.left_out.push(alternates_note(deck.alternates));
    }
    let what = header(total, hidden, with_notes);
    let next = cut_at.and_then(|pos| (pos + 1 < asked.len()).then(|| ranges(&asked[pos + 1..])));
    let text = grid.finish(deck.notes, next.as_deref());
    Ok((what, text))
}

/// The note for alternate blocks: which version was read.
pub fn alternates_note(n: usize) -> String {
    format!("{n} alternate block{} (mc:AlternateContent): the version a viewer shows was read, the other was not", if n == 1 { "" } else { "s" })
}

/// `presentation, 12 slides (1 hidden), 4 with notes`.
pub fn header(total: usize, hidden: usize, with_notes: usize) -> String {
    let mut what = format!("presentation, {total} slide{}", if total == 1 { "" } else { "s" });
    if hidden > 0 {
        what.push_str(&format!(" ({hidden} hidden)"));
    }
    if with_notes > 0 {
        what.push_str(&format!(", {with_notes} with notes"));
    }
    what
}
