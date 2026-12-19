//! The router's device names matched to the cards `nvidia-smi` (or the sysfs probe) sees (local-models.md section 13.3). Vulkan
//! numbers the cards in the opposite order to nvidia-smi on the owner's machine, so the order is never assumed: a device is matched by
//! the card's name, and among cards of one name by rank of free memory. Pure.

use kagent_core::platform::gpu::Gpu;

use super::llama_args::Split;
use super::presets::Cards;

/// One line of `llama-server --list-devices`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub description: String,
    pub total_mb: u64,
    pub free_mb: u64,
}

/// What the page says when no device matched.
pub const UNMATCHED: &str = "the cards could not be matched to llama-server's devices: it places the model itself";

/// The devices of `llama-server --list-devices`. The format is NOT documented: a line `<Name>: <description> (<total> MiB, <free>
/// MiB free)` is read (an assumption, not recorded output), anything else is skipped.
pub fn parse_devices(out: &str) -> Vec<Device> {
    out.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<Device> {
    let (name, rest) = line.trim().split_once(": ")?;
    let plain = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && name.ends_with(|c: char| c.is_ascii_digit());
    if !plain {
        return None;
    }
    let (description, memory) = rest.rsplit_once(" (")?;
    let (total, free) = memory.strip_suffix(')')?.split_once(", ")?;
    let mib = |s: &str, tail: &str| s.trim().strip_suffix(tail).and_then(|n| n.trim().parse::<u64>().ok());
    Some(Device { name: name.into(), description: description.trim().into(), total_mb: mib(total, "MiB")?, free_mb: mib(free, "MiB free")? })
}

/// Whether a device's `description` names the card `name` (both lower-cased): the same text, or the name followed by the end or by
/// anything but another word (`nvidia rtx a2000 (ampere)` names `nvidia rtx a2000`; `rtx 3060 ti` does not name `rtx 3060`).
fn names_card(description: &str, name: &str, exact: bool) -> bool {
    if exact {
        return description == name;
    }
    description.match_indices(name).any(|(at, _)| {
        let before = description[..at].chars().next_back();
        let after = description[at + name.len()..].trim_start_matches(' ');
        before.is_none_or(|c| !c.is_alphanumeric()) && !after.starts_with(char::is_alphanumeric)
    })
}

/// For each card, the index of its device, or `None`. A device is a card's when its description is the card's name, and only then
/// when it names the card (`names_card`); exact names are matched first, so a card never takes the device of a longer name. Among cards
/// and devices of the same name the one with the most free memory goes with the one with the most free memory.
pub fn match_cards(gpus: &[Gpu], devices: &[Device]) -> Vec<Option<usize>> {
    let mut out = vec![None; gpus.len()];
    let mut taken = vec![false; devices.len()];
    let mut names: Vec<String> = gpus.iter().map(|g| g.name.to_ascii_lowercase()).filter(|n| !n.is_empty()).collect();
    names.sort();
    names.dedup();
    for exact in [true, false] {
        for name in &names {
            let mut cards: Vec<usize> = (0..gpus.len()).filter(|i| out[*i].is_none() && gpus[*i].name.to_ascii_lowercase() == *name).collect();
            let mut devs: Vec<usize> = (0..devices.len()).filter(|i| !taken[*i] && names_card(&devices[*i].description.to_ascii_lowercase(), name, exact)).collect();
            cards.sort_by(|a, b| gpus[*b].vram_free_mb.cmp(&gpus[*a].vram_free_mb).then(a.cmp(b)));
            devs.sort_by(|a, b| devices[*b].free_mb.cmp(&devices[*a].free_mb).then(a.cmp(b)));
            for (c, d) in cards.into_iter().zip(devs) {
                out[c] = Some(d);
                taken[d] = true;
            }
        }
    }
    out
}

/// Whole percent of `free`, adding up to 100 (the last share takes the rounding).
fn shares(free: &[u64]) -> Vec<u32> {
    let sum: u64 = free.iter().sum::<u64>().max(1);
    let mut v: Vec<u32> = free.iter().map(|f| ((f * 100 + sum / 2) / sum) as u32).collect();
    let total: u32 = v.iter().sum();
    if let Some(last) = v.last_mut() {
        *last = (*last + 100).saturating_sub(total);
    }
    v
}

/// The cards of a preset for the fit's `split`: one card by its device name; several with the most free memory first and their
/// shares of the free memory. `Err(UNMATCHED)` with empty cards when nothing could be matched.
pub fn cards_for(split: &Split, gpus: &[Gpu], devices: &[Device]) -> Result<Cards, &'static str> {
    if gpus.is_empty() {
        return Ok(Cards::default());
    }
    let matched = match_cards(gpus, devices);
    let name = |i: usize| matched.get(i).copied().flatten().map(|d| devices[d].name.clone());
    match split {
        Split::One(i) => name(*i).map(|n| Cards { device: vec![n], split: None }).ok_or(UNMATCHED),
        Split::Layers(_) => {
            let mut on: Vec<usize> = (0..gpus.len()).filter(|i| name(*i).is_some()).collect();
            on.sort_by(|a, b| gpus[*b].vram_free_mb.cmp(&gpus[*a].vram_free_mb).then(a.cmp(b)));
            match on.len() {
                0 => Err(UNMATCHED),
                1 => Ok(Cards { device: vec![name(on[0]).unwrap_or_default()], split: None }),
                _ => Ok(Cards { device: on.iter().filter_map(|i| name(*i)).collect(), split: Some(shares(&on.iter().map(|i| gpus[*i].vram_free_mb).collect::<Vec<_>>())) }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ASSUMED format, not recorded and not documented (local-models.md section 13.3): the owner's two RTX 3060, Vulkan0 being
    /// nvidia-smi's card 1 (the desktop's), as the measurements found.
    const LIST: &str = "ggml_vulkan: Found 2 Vulkan devices:\nAvailable devices:\n  Vulkan0: NVIDIA GeForce RTX 3060 (12288 MiB, 10225 MiB free)\n  Vulkan1: NVIDIA GeForce RTX 3060 (12288 MiB, 12000 MiB free)\n";

    fn card(name: &str, total: u64, free: u64) -> Gpu {
        Gpu { name: name.into(), vram_total_mb: total, vram_free_mb: free, source: "nvidia-smi".into() }
    }

    /// nvidia-smi's order: card 0 is idle, card 1 carries the desktop.
    fn owners() -> Vec<Gpu> {
        vec![card("NVIDIA GeForce RTX 3060", 12288, 12000), card("NVIDIA GeForce RTX 3060", 12288, 10225)]
    }

    #[test]
    fn the_device_lines_are_read_and_anything_else_is_skipped() {
        let d = parse_devices(LIST);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0], Device { name: "Vulkan0".into(), description: "NVIDIA GeForce RTX 3060".into(), total_mb: 12288, free_mb: 10225 });
        assert!(parse_devices("Vulkan0: something without memory\nerror: no devices\n: (1 MiB, 1 MiB free)\n").is_empty());
        assert_eq!(parse_devices("  CUDA1: NVIDIA RTX A2000 (Ampere) (6144 MiB, 5000 MiB free)")[0].description, "NVIDIA RTX A2000 (Ampere)");
    }

    #[test]
    fn the_swapped_order_is_matched_by_free_memory_and_the_split_puts_the_freer_card_first() {
        let (gpus, devices) = (owners(), parse_devices(LIST));
        assert_eq!(match_cards(&gpus, &devices), vec![Some(1), Some(0)], "nvidia card 0 is Vulkan1, card 1 is Vulkan0");
        let all = cards_for(&Split::Layers(vec![1, 1]), &gpus, &devices).unwrap();
        assert_eq!(all, Cards { device: vec!["Vulkan1".into(), "Vulkan0".into()], split: Some(vec![54, 46]) });
        assert_eq!(cards_for(&Split::One(0), &gpus, &devices).unwrap(), Cards { device: vec!["Vulkan1".into()], split: None });
        assert_eq!(cards_for(&Split::One(1), &gpus, &devices).unwrap().device, vec!["Vulkan0".to_string()]);
    }

    #[test]
    fn cards_that_match_no_device_leave_the_placement_to_the_server() {
        let gpus = owners();
        assert_eq!(cards_for(&Split::Layers(vec![1, 1]), &gpus, &[]), Err(UNMATCHED));
        let amd = parse_devices("  Vulkan0: AMD Radeon RX 7900 XTX (24560 MiB, 24000 MiB free)");
        assert_eq!(cards_for(&Split::One(0), &gpus, &amd), Err(UNMATCHED));
        // One of two matched: that one card alone.
        let one = parse_devices("  Vulkan0: NVIDIA GeForce RTX 3060 (12288 MiB, 10225 MiB free)");
        assert_eq!(cards_for(&Split::Layers(vec![1, 1]), &gpus, &one).unwrap(), Cards { device: vec!["Vulkan0".into()], split: None });
        // No card at all: nothing to write.
        assert_eq!(cards_for(&Split::One(0), &[], &[]).unwrap(), Cards::default());
        assert_eq!(shares(&[1, 1, 1]), vec![33, 33, 34]);
    }

    #[test]
    fn a_name_matches_exactly_first_and_never_takes_the_device_of_a_longer_name() {
        // An RTX 3060 and an RTX 3060 Ti; the Ti has more free memory and is listed first.
        let gpus = vec![card("NVIDIA GeForce RTX 3060", 12288, 9000), card("NVIDIA GeForce RTX 3060 Ti", 8192, 8000)];
        let devices = parse_devices("  Vulkan0: NVIDIA GeForce RTX 3060 Ti (8192 MiB, 8000 MiB free)\n  Vulkan1: NVIDIA GeForce RTX 3060 (12288 MiB, 9000 MiB free)\n");
        assert_eq!(match_cards(&gpus, &devices), vec![Some(1), Some(0)]);
        // Only the Ti is listed: the RTX 3060 matches nothing.
        let only_ti = parse_devices("  Vulkan0: NVIDIA GeForce RTX 3060 Ti (8192 MiB, 8000 MiB free)");
        assert_eq!(match_cards(&gpus[..1], &only_ti), vec![None]);
        // A description with more after the name still names the card.
        let a2000 = parse_devices("  CUDA0: NVIDIA RTX A2000 (Ampere) (6144 MiB, 5000 MiB free)");
        assert_eq!(match_cards(&[card("NVIDIA RTX A2000", 6144, 5000)], &a2000), vec![Some(0)]);
        assert_eq!(match_cards(&[card("NVIDIA RTX A2000", 6144, 5000)], &parse_devices("  CUDA0: NVIDIA RTX A20001 (6144 MiB, 5000 MiB free)")), vec![None]);
    }
}
