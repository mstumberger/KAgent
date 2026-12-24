//! Unit tests of the cut notes (moved from util.rs).

use super::*;

#[test]
fn a_cut_result_says_what_was_cut_and_how_to_get_the_rest() {
    assert_eq!(more_note(10, 10, "x"), "");
    assert_eq!(more_note(3, 10, "x"), "");
    assert_eq!(more_note(12, 10, "raise limit"), "... 2 more not shown (raise limit)\n");
    assert_eq!(cut_with_note("abc", 10, "x"), "abc");
    assert_eq!(cut_with_note("abcdefghij", 4, "export it"), "abcd\n[cut: 6 of 10 characters not shown (export it)]");
    // A cut in the middle of a character keeps the characters whole.
    assert!(cut_with_note("ččččč", 5, "x").starts_with("čč\n[cut: 3 of 5 characters"), "{}", cut_with_note("ččččč", 5, "x"));
}
