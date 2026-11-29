//! Where a model can live on this machine (local-models.md section 8): on one card, split across
//! all cards, or with part of it in system RAM. Pure functions; the page and the dialog call them
//! with what the probes saw.

use kagent_core::platform::gpu::Gpu;
use serde::Serialize;

/// What a card keeps for itself (context buffers, the display), per card.
pub const OVERHEAD_MB: u64 = 1024;
/// Free RAM that must stay for the system when part of a model goes there.
pub const RAM_RESERVE_MB: u64 = 4096;

/// What a file needs loaded: its size and 10 % for the context and buffers.
pub fn need_for_file(size_mb: u64) -> u64 {
    size_mb + size_mb / 10
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Class {
    /// In the memory of the largest card.
    OneCard,
    /// Split across all cards by layers.
    AllCards,
    /// The cards take what they can, the rest is in system RAM.
    Offload,
    /// No card: runs on the processor, slowly.
    Cpu,
    TooBig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub class: Class,
    pub need_mb: u64,
    /// What stays on the cards.
    pub gpu_mb: u64,
    /// What goes to system RAM.
    pub ram_mb: u64,
    /// With the owner's permission to offload it would fit; he has not given it.
    pub offload_possible: bool,
    /// What it costs or why it does not fit, in words.
    pub note: Option<String>,
}

fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

fn done(class: Class, need_mb: u64, gpu_mb: u64, ram_mb: u64, note: Option<String>) -> Placement {
    Placement { class, need_mb, gpu_mb, ram_mb, offload_possible: false, note }
}

/// The memory a model of `need_mb` may use on the largest card, and on all cards together.
pub fn capacity(cards: &[Gpu]) -> (u64, u64) {
    let one = cards.iter().map(|g| g.vram_total_mb).max().unwrap_or(0).saturating_sub(OVERHEAD_MB);
    let all = cards.iter().map(|g| g.vram_total_mb.saturating_sub(OVERHEAD_MB)).sum();
    (one, all)
}

/// The class of a model that needs `need_mb`. `offload_ok`: the owner allows part of it in RAM (the
/// model is a sparse mixture of experts, or he asked for it).
pub fn place(need_mb: u64, cards: &[Gpu], ram_free_mb: u64, ram_total_mb: u64, offload_ok: bool) -> Placement {
    if cards.is_empty() {
        return if need_mb * 2 <= ram_total_mb {
            done(Class::Cpu, need_mb, 0, need_mb, Some("No graphics card: it runs on the processor and is slow".into()))
        } else {
            done(Class::TooBig, need_mb, 0, 0, Some(format!("Needs about {}; this machine has {} of RAM", gb(need_mb), gb(ram_total_mb))))
        };
    }
    let (one, all) = capacity(cards);
    if need_mb <= one {
        return done(Class::OneCard, need_mb, need_mb, 0, None);
    }
    if cards.len() >= 2 && need_mb <= all {
        return done(Class::AllCards, need_mb, need_mb, 0, Some(format!("Split across {} cards by layers; the slowest card sets the speed", cards.len())));
    }
    let on_cards = if cards.len() >= 2 { all } else { one };
    let in_ram = need_mb - on_cards;
    if in_ram + RAM_RESERVE_MB <= ram_free_mb {
        let note = format!("About {} stay in RAM and {} on the cards: slower, and mainly useful for models with few active parameters (mixture of experts)", gb(in_ram), gb(on_cards));
        if offload_ok {
            return done(Class::Offload, need_mb, on_cards, in_ram, Some(note));
        }
        let mut p = done(Class::TooBig, need_mb, 0, 0, Some(format!("Needs about {}; the cards hold {}. {note}", gb(need_mb), gb(on_cards))));
        p.offload_possible = true;
        return p;
    }
    done(Class::TooBig, need_mb, 0, 0, Some(format!("Needs about {}; the cards hold {} and {} of RAM are free", gb(need_mb), gb(on_cards), gb(ram_free_mb))))
}

/// A sparse mixture-of-experts model: the GGUF header has more than one expert, or the name says
/// `-A3B`-style active parameters or `moe`.
pub fn is_sparse(name: &str, expert_count: Option<u64>) -> bool {
    if expert_count.is_some_and(|n| n > 1) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("moe") {
        return true;
    }
    // `-a3b`, `_a4b`, `-a22b`: a letter A and the active parameters between separators.
    let b = lower.as_bytes();
    (0..b.len()).any(|i| {
        b[i] == b'a' && (i == 0 || matches!(b[i - 1], b'-' | b'_' | b'.' | b' ')) && {
            let digits = lower[i + 1..].chars().take_while(|c| c.is_ascii_digit()).count();
            digits > 0 && lower[i + 1 + digits..].starts_with('b') && !lower[i + 2 + digits..].starts_with(|c: char| c.is_ascii_alphabetic())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(total: u64) -> Gpu {
        Gpu { name: "Test".into(), vram_total_mb: total, vram_free_mb: total, source: "nvidia-smi".into() }
    }

    const G: u64 = 1024;

    /// (cards, need, free RAM, offload allowed) -> (class, on cards, in RAM)
    #[test]
    fn the_table_for_one_card_two_cards_and_offload() {
        let one = [card(12 * G)];
        let two = [card(12 * G), card(12 * G)];
        let mixed = [card(12 * G), card(8 * G)];
        let ram = 64 * G;
        let t = |cards: &[Gpu], need: u64, free: u64, off: bool| {
            let p = place(need, cards, free, 64 * G, off);
            (p.class, p.gpu_mb, p.ram_mb)
        };
        // One card: the overhead of 1 GB is kept.
        assert_eq!(t(&one, 11 * G, ram, false), (Class::OneCard, 11 * G, 0));
        assert_eq!(t(&one, 11 * G + 1, ram, false).0, Class::TooBig);
        // Two cards: 23 GB between them (24 minus 2 x 1).
        assert_eq!(t(&two, 11 * G + 1, ram, false), (Class::AllCards, 11 * G + 1, 0));
        assert_eq!(t(&two, 22 * G, ram, false).0, Class::AllCards);
        assert_eq!(t(&two, 22 * G + 1, ram, false).0, Class::TooBig);
        // Different cards: one card is the largest, all cards the sum of what each can hold.
        assert_eq!(t(&mixed, 11 * G, ram, false).0, Class::OneCard);
        assert_eq!(t(&mixed, 17 * G, ram, false).0, Class::AllCards);
        assert_eq!(t(&mixed, 18 * G + 1, ram, false).0, Class::TooBig);
        // Offload: the rest in RAM, bounded by the free RAM minus the reserve, and only when allowed.
        assert_eq!(t(&one, 30 * G, ram, true), (Class::Offload, 11 * G, 19 * G));
        assert_eq!(t(&two, 40 * G, ram, true), (Class::Offload, 22 * G, 18 * G));
        assert_eq!(t(&one, 30 * G, 23 * G, true).0, Class::Offload, "19 GB and 4 GB of reserve fit in 23 GB");
        assert_eq!(t(&one, 30 * G, 23 * G - 1, true).0, Class::TooBig, "one MB short");
        assert_eq!(t(&one, 30 * G, ram, false).0, Class::TooBig, "not allowed");
    }

    #[test]
    fn offload_without_permission_says_it_would_fit_and_what_it_costs() {
        let p = place(30 * G, &[card(12 * G)], 64 * G, 64 * G, false);
        assert_eq!(p.class, Class::TooBig);
        assert!(p.offload_possible);
        let note = p.note.unwrap();
        assert!(note.contains("19.0 GB stay in RAM") && note.contains("slower"), "{note}");
        let p = place(300 * G, &[card(12 * G)], 64 * G, 64 * G, true);
        assert!(!p.offload_possible && p.class == Class::TooBig, "more than the RAM has");
        assert!(p.note.unwrap().contains("of RAM are free"));
    }

    #[test]
    fn no_card_is_the_processor() {
        let p = place(8 * G, &[], 30 * G, 32 * G, false);
        assert_eq!((p.class, p.ram_mb), (Class::Cpu, 8 * G));
        assert_eq!(place(16 * G + 1, &[], 30 * G, 32 * G, false).class, Class::TooBig);
        assert_eq!(place(16 * G, &[], 30 * G, 32 * G, false).class, Class::Cpu);
    }

    #[test]
    fn a_file_needs_ten_percent_more() {
        assert_eq!(need_for_file(10_000), 11_000);
        assert_eq!(need_for_file(0), 0);
    }

    #[test]
    fn sparse_models_by_header_or_name() {
        assert!(is_sparse("x", Some(128)) && !is_sparse("x", Some(1)) && !is_sparse("x", None));
        assert!(is_sparse("Qwen3-Coder-30B-A3B-Instruct", None));
        assert!(is_sparse("gemma-4-26B-A4B-it", None));
        assert!(is_sparse("Mixtral-8x7B-MoE", None));
        assert!(is_sparse("model-a22b-q4", None));
        assert!(!is_sparse("Llama-3.1-8B-Instruct", None));
        assert!(!is_sparse("Qwen2.5-7B-Instruct-Q4_K_M", None));
        assert!(!is_sparse("a3beta", None), "a letter after the b is a word, not active parameters");
    }
}
