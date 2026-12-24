//! An odp presentation as text (office-documents.md section 3.6): `content.xml` in two passes, the page list first (in document order, hidden
//! ones marked), then the asked pages through `PageReader`. `table:formula`-like things do not exist here; scripts and forms are never read.
//! Hidden pages are read and labelled. The attribute and style names for a hidden page are not confirmed in documentation.

use super::office::xml_part;
use super::office_grid::Grid;
use super::office_odp_page::PageReader;
use super::office_pkg::{Limits, Notes};
use super::office_pptx::header;
use super::office_xlsx::asked_sections;
use super::office_zip::{Budget, Zip};
use super::pdf::ranges;
use super::xml_scan::{Event, Scanner, MAX_DEPTH};

const CONTENT: &str = "content.xml";

/// `presentation:visibility`: absent or `visible` shows the page; `hidden` and any value not known (failing closed) hide it.
fn hidden_page(v: Option<&str>) -> bool {
    !matches!(v, None | Some("visible"))
}

struct PageRef {
    hidden: bool,
}

/// Pass 1: the pages (`draw:page`) in document order (at most `limits.rels`). A page is hidden by `presentation:visibility="hidden"` on it or
/// on its automatic style's properties.
fn pages(xml: &str, limits: &Limits, notes: &mut Notes) -> Result<Vec<PageRef>, String> {
    let (mut hidden_styles, mut style): (Vec<String>, Option<String>) = (Vec::new(), None);
    let (mut out, mut depth, mut over) = (Vec::new(), 0usize, false);
    for event in Scanner::new(xml, MAX_DEPTH) {
        match event.map_err(|e| format!("{CONTENT}: {e}"))? {
            Event::Start { name: "style:style", attrs, empty } => style = (!empty).then(|| attrs.get("style:name").unwrap_or_default()),
            Event::Start { name, attrs, .. } if style.is_some() && name != "style:style" => {
                if let Some(s) = style.as_ref().filter(|_| hidden_page(attrs.get("presentation:visibility").as_deref())) {
                    hidden_styles.push(s.clone());
                }
            }
            Event::End { name: "style:style" } => style = None,
            Event::Start { name: "draw:page", attrs, empty } => {
                if depth == 0 {
                    if out.len() >= limits.rels {
                        over = true;
                    } else {
                        let by_style = attrs.get("draw:style-name").is_some_and(|s| hidden_styles.contains(&s));
                        out.push(PageRef { hidden: by_style || hidden_page(attrs.get("presentation:visibility").as_deref()) });
                    }
                }
                depth += usize::from(!empty);
            }
            Event::End { name: "draw:page" } => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if over {
        notes.left_out.push(format!("slides past {} are not listed", limits.rels));
    }
    Ok(out)
}

/// The text of the presentation in `zip` and its header's words (`presentation, 12 slides (1 hidden), 4 with notes`; the notes count is of the
/// slides read in this call). `pages`: the slides to read, by number.
pub fn read(zip: &Zip, limits: &Limits, pages_asked: Option<&[u32]>, budget: &mut Budget, notes: &mut Notes) -> Result<(String, String), String> {
    let Some(xml) = xml_part(zip, CONTENT, budget)? else { return Ok(("presentation, 0 slides".into(), String::new())) };
    let list = pages(&xml, limits, notes)?;
    let total = list.len();
    let hidden = list.iter().filter(|p| p.hidden).count();
    let asked = asked_sections(pages_asked, total, "presentation", "slides", limits.slides_per_call, notes);
    let mut grid = Grid::new(limits);
    let (mut index, mut skip, mut with_notes, mut cut_at) = (0usize, 0usize, 0usize, None);
    let mut reader: Option<PageReader> = None;
    let (mut over, mut cells_over) = (0u64, 0u64);
    for event in Scanner::new(&xml, MAX_DEPTH) {
        let event = event.map_err(|e| format!("{CONTENT}: {e}"))?;
        if let Some(r) = reader.as_mut() {
            match &event {
                Event::Start { name, attrs, empty } => {
                    r.depth += usize::from(!empty);
                    r.start(name, attrs, *empty);
                }
                Event::End { name } if r.depth > 0 => {
                    r.depth -= 1;
                    r.end(name);
                }
                Event::End { .. } => {
                    if let Some(done) = reader.take() {
                        with_notes += usize::from(!done.page.notes.items.is_empty());
                        over += done.comments_over;
                        cells_over += done.cells_over;
                        grid.section(&heading(index, total, list[index - 1].hidden), format!("slide {index}"));
                        done.page.print(&mut grid);
                        if grid.stopped() {
                            cut_at = asked.iter().position(|n| *n as usize == index);
                            break;
                        }
                    }
                }
                Event::Text(t) => r.text(t),
            }
            continue;
        }
        match event {
            Event::Start { empty: false, .. } if skip > 0 => skip += 1,
            Event::End { .. } if skip > 0 => skip -= 1,
            Event::Start { name: "draw:page", empty, .. } => {
                index += 1;
                let wanted = index <= total && asked.binary_search(&u32::try_from(index).unwrap_or(u32::MAX)).is_ok();
                if !wanted {
                    skip = usize::from(!empty);
                } else if empty {
                    grid.section(&heading(index, total, list[index - 1].hidden), format!("slide {index}"));
                    grid.line("(no text on this slide)");
                    if grid.stopped() {
                        cut_at = asked.iter().position(|n| *n as usize == index);
                        break;
                    }
                } else {
                    reader = Some(PageReader::new(limits));
                }
            }
            _ => {}
        }
    }
    if over > 0 {
        notes.left_out.push(format!("{over} comments past {} in one slide: not read", limits.comments));
    }
    if cells_over > 0 {
        notes.left_out.push(format!("{cells_over} repeated table cells past what a row of {} cells and the answer hold: not printed", limits.row_cells));
    }
    let next = cut_at.and_then(|pos| (pos + 1 < asked.len()).then(|| ranges(&asked[pos + 1..])));
    let text = grid.finish(notes, next.as_deref());
    Ok((header(total, hidden, with_notes), text))
}

fn heading(n: usize, total: usize, hidden: bool) -> String {
    format!("## Slide {n} of {total}{}", if hidden { " (hidden)" } else { "" })
}
