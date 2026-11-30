//! Which block an item belongs to (time-tracker.md section 11.1): by time first, then by folder. A pure function.

use super::Item;

/// The span and folder of a work block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub start: i64,
    pub end: i64,
    pub folder: String,
}

fn same_place(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && (std::path::Path::new(a).starts_with(b) || std::path::Path::new(b).starts_with(a))
}

/// For each item the index of its block, or `None`. A block holds an item that overlaps it, with `slack` seconds after its end; of several the
/// one whose span holds the item's start wins, then the one in the item's folder, then the earliest. An item with a folder and no block in time
/// goes to the nearest block of that folder.
pub fn place(items: &[Item], blocks: &[Span], slack: i64) -> Vec<Option<usize>> {
    items
        .iter()
        .map(|i| {
            let in_time: Vec<usize> = (0..blocks.len()).filter(|&n| blocks[n].start <= i.end && i.start <= blocks[n].end + slack).collect();
            let best = in_time.iter().copied().min_by_key(|&n| {
                let b = &blocks[n];
                (!(b.start <= i.start && i.start <= b.end), !same_place(&i.folder, &b.folder), b.start)
            });
            best.or_else(|| {
                (0..blocks.len())
                    .filter(|&n| same_place(&i.folder, &blocks[n].folder))
                    .min_by_key(|&n| (i.start - blocks[n].start).abs().min((i.start - blocks[n].end).abs()))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t: i64, folder: &str) -> Item {
        Item::new("git", "commit", format!("{t}"), t, t, "x").folder(folder)
    }

    fn span(start: i64, end: i64, folder: &str) -> Span {
        Span { start, end, folder: folder.into() }
    }

    #[test]
    fn time_joins_first_and_the_folder_breaks_a_tie() {
        let blocks = [span(100, 200, "/w/a"), span(150, 300, "/w/b"), span(1000, 1100, "/w/a")];
        let got = place(&[at(120, ""), at(180, "/w/b/sub"), at(180, "/w/a"), at(205, ""), at(305, ""), at(500, "")], &blocks, 10);
        assert_eq!(got, [Some(0), Some(1), Some(0), Some(1), Some(1), None], "inside by time; the tie goes to the folder; slack after the end; nothing near and no folder: none");
    }

    #[test]
    fn an_item_with_a_folder_and_no_block_in_time_goes_to_the_nearest_block_of_that_folder() {
        let blocks = [span(100, 200, "/w/a"), span(1000, 1100, "/w/a"), span(400, 500, "/w/b")];
        assert_eq!(place(&[at(900, "/w/a")], &blocks, 0), [Some(1)]);
        assert_eq!(place(&[at(900, "/other")], &blocks, 0), [None]);
    }

    #[test]
    fn a_call_joins_a_block_it_overlaps() {
        let call = Item::new("microphone", "call", "k", 50, 120, "Zoom");
        assert_eq!(place(&[call], &[span(100, 200, "")], 0), [Some(0)]);
    }
}
