//! The taxonomy of a language and the sampler (training.md section 4): concepts x task types x difficulty x domain, drawn
//! from a seed so that the data is spread out, with a share of the concepts set aside as the held-out set.

use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::SeedableRng;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::types::Cell;

const RUST: &str = include_str!("data/rust.json");

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Concept {
    pub id: String,
    pub name: String,
    pub group: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskType {
    pub id: String,
    pub testable: bool,
    pub note: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Taxonomy {
    #[allow(dead_code)] // the shape of the file; read by its test
    pub schema_version: u32,
    pub language: String,
    pub label: String,
    pub concepts: Vec<Concept>,
    pub task_types: Vec<TaskType>,
    pub difficulties: Vec<String>,
    pub domains: Vec<String>,
}

/// The shipped taxonomy of `language`.
pub fn shipped(language: &str) -> Option<Taxonomy> {
    match language {
        "rust" => serde_json::from_str(RUST).ok(),
        _ => None,
    }
}

/// SHA-256 of the instruction, lower-cased, runs of white space as one space (training.md section 4).
pub fn instruction_hash(instruction: &str) -> String {
    let norm: String = instruction.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let digest = Sha256::digest(norm.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

impl Taxonomy {
    pub fn concept_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.concepts.iter().find(|c| c.id == id).map(|c| c.name.as_str()).unwrap_or(id)
    }

    pub fn note(&self, task_type: &str) -> &str {
        self.task_types.iter().find(|t| t.id == task_type).map(|t| t.note.as_str()).unwrap_or("")
    }

    /// What the page shows of the area: its name, the concepts by group, the task types, the sizes of the rest.
    pub fn summary(&self) -> serde_json::Value {
        serde_json::json!({
            "language": self.language, "label": self.label,
            "concepts": self.concepts.iter().map(|c| serde_json::json!({"id": c.id, "name": c.name, "group": c.group})).collect::<Vec<_>>(),
            "taskTypes": self.task_types.iter().map(|t| serde_json::json!({"id": t.id, "testable": t.testable})).collect::<Vec<_>>(),
            "difficulties": self.difficulties, "domains": self.domains.len(),
        })
    }

    /// The ids of the held-out concepts: `ceil(15 %)` of them, at least 1 and at most a third, picked by the seed.
    pub fn heldout_concepts(&self, seed: u64) -> Vec<String> {
        let n = self.concepts.len();
        let k = ((n as f64 * 0.15).ceil() as usize).clamp(1, (n / 3).max(1));
        let mut ids: Vec<String> = self.concepts.iter().map(|c| c.id.clone()).collect();
        ids.sort();
        ids.shuffle(&mut StdRng::seed_from_u64(seed ^ 0x4845_4c44));
        ids.truncate(k);
        ids.sort();
        ids
    }

    /// `n` cells: stratified (a value is used again only after every other value has been used) and reproducible. About 15 % of
    /// the cells are in held-out concepts and only of testable task types.
    pub fn sample(&self, n: u32, seed: u64) -> Vec<Cell> {
        let held = self.heldout_concepts(seed);
        let mut rng = StdRng::seed_from_u64(seed);
        let train_concepts: Vec<&Concept> = self.concepts.iter().filter(|c| !held.contains(&c.id)).collect();
        let held_concepts: Vec<&Concept> = self.concepts.iter().filter(|c| held.contains(&c.id)).collect();
        let testable: Vec<&TaskType> = self.task_types.iter().filter(|t| t.testable).collect();
        let all_types: Vec<&TaskType> = self.task_types.iter().collect();
        let mut deck_train = Deck::new(train_concepts.iter().map(|c| c.id.clone()).collect());
        let mut deck_held = Deck::new(held_concepts.iter().map(|c| c.id.clone()).collect());
        let mut types_train = Deck::new(all_types.iter().map(|t| t.id.clone()).collect());
        let mut types_held = Deck::new(testable.iter().map(|t| t.id.clone()).collect());
        let mut difficulties = Deck::new(self.difficulties.clone());
        let mut domains = Deck::new(self.domains.clone());
        let held_every = if n >= 7 { 7 } else { 0 };
        (0..n)
            .map(|index| {
                // Every seventh cell is a held-out one (about 14 %), the first cell never.
                let heldout = held_every > 0 && index % held_every == held_every - 1 && !held_concepts.is_empty();
                let concept = if heldout { deck_held.draw(&mut rng) } else { deck_train.draw(&mut rng) };
                let task_type = if heldout { types_held.draw(&mut rng) } else { types_train.draw(&mut rng) };
                Cell { index, concept, task_type, difficulty: difficulties.draw(&mut rng), domain: domains.draw(&mut rng), heldout }
            })
            .collect()
    }
}

/// A shuffled list drawn from in order; when it is used up it is shuffled again.
struct Deck {
    all: Vec<String>,
    left: Vec<String>,
}

impl Deck {
    fn new(all: Vec<String>) -> Self {
        Self { all, left: Vec::new() }
    }

    fn draw(&mut self, rng: &mut StdRng) -> String {
        if self.left.is_empty() {
            self.left = self.all.clone();
            self.left.shuffle(rng);
        }
        self.left.pop().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    #[test]
    fn the_shipped_taxonomy_loads_and_has_the_shape_the_spec_says() {
        let t = shipped("rust").unwrap();
        assert_eq!((t.language.as_str(), t.label.as_str(), t.schema_version), ("rust", "Rust", 1));
        assert!(t.concepts.len() >= 20 && t.domains.len() == 18 && t.difficulties.len() == 3);
        assert!(t.concepts.iter().all(|c| !c.group.is_empty()));
        let testable = |id: &str| t.task_types.iter().find(|x| x.id == id).unwrap().testable;
        assert!(testable("implement") && !testable("explain") && !t.note("fix_bug").is_empty());
        assert_eq!(t.summary()["concepts"].as_array().unwrap().len(), t.concepts.len());
        assert_eq!(t.summary()["language"], "rust");
        assert!(shipped("cobol").is_none());
        let ids: BTreeSet<&str> = t.concepts.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids.len(), t.concepts.len(), "concept ids are unique");
    }

    #[test]
    fn the_same_seed_draws_the_same_cells_and_another_seed_others() {
        let t = shipped("rust").unwrap();
        assert_eq!(t.sample(60, 5), t.sample(60, 5));
        assert_ne!(t.sample(60, 5), t.sample(60, 6));
        assert_eq!(t.sample(60, 5)[..20], t.sample(20, 5)[..20], "a longer run extends a shorter one");
    }

    #[test]
    fn the_cells_are_spread_out() {
        let t = shipped("rust").unwrap();
        let held = t.heldout_concepts(11);
        let cells = t.sample(180, 11);
        let train: Vec<&Cell> = cells.iter().filter(|c| !c.heldout).collect();
        let mut per_concept: BTreeMap<&str, u32> = BTreeMap::new();
        for c in &train {
            *per_concept.entry(c.concept.as_str()).or_default() += 1;
        }
        let (min, max) = (per_concept.values().min().unwrap(), per_concept.values().max().unwrap());
        assert!(max - min <= 1, "concepts are used evenly: {per_concept:?}");
        assert_eq!(per_concept.len(), t.concepts.len() - held.len());
        let spread = |cells: Vec<&Cell>, field: fn(&Cell) -> String| {
            let mut counts: BTreeMap<String, u32> = BTreeMap::new();
            for c in cells {
                *counts.entry(field(c)).or_default() += 1;
            }
            assert!(counts.values().max().unwrap() - counts.values().min().unwrap() <= 1, "{counts:?}");
        };
        spread(train.clone(), |c| c.task_type.clone());
        spread(cells.iter().collect(), |c| c.difficulty.clone());
        spread(cells.iter().collect(), |c| c.domain.clone());
    }

    #[test]
    fn a_share_of_the_concepts_is_held_out_and_only_testable_tasks_are_drawn_for_it() {
        let t = shipped("rust").unwrap();
        let held = t.heldout_concepts(3);
        assert!((1..=t.concepts.len() / 3).contains(&held.len()) && held.len() == 4, "{held:?}");
        let cells = t.sample(200, 3);
        let h: Vec<&Cell> = cells.iter().filter(|c| c.heldout).collect();
        assert!(h.len() >= 25 && h.len() <= 32, "about 15 %: {}", h.len());
        assert!(h.iter().all(|c| held.contains(&c.concept) && t.task_types.iter().find(|x| x.id == c.task_type).unwrap().testable));
        assert!(cells.iter().filter(|c| !c.heldout).all(|c| !held.contains(&c.concept)), "by concept: a train cell never uses a held-out concept");
        assert!(!cells[0].heldout);
    }

    #[test]
    fn the_hash_ignores_case_and_spacing_only() {
        assert_eq!(instruction_hash("Write  a\nfunction"), instruction_hash("write a function"));
        assert_ne!(instruction_hash("write a function"), instruction_hash("write a function."));
        assert_eq!(instruction_hash("x").len(), 64);
    }
}
