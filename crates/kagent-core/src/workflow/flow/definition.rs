//! The definition of a flow (flows.md section 2.1): the nodes, the edges and the pipeline definition made from it for the code that reads a
//! run's definition.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::output::Scalar;
use crate::workflow::budget::Budget;
use crate::workflow::checks::{CheckCommand, DEFAULT_TIMEOUT};
use crate::workflow::definition::{parse_budget, Definition, ForEach, Kind, Role, Step, WorkerRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Equals,
    Contains,
    Lt,
    Gt,
}

impl Op {
    pub fn word(self) -> &'static str {
        match self {
            Self::Equals => "equals",
            Self::Contains => "contains",
            Self::Lt => "lt",
            Self::Gt => "gt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndResult {
    Ok,
    Failed,
}

/// Who may start a flow (flows.md section 3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartBy {
    Hand,
    Schedule,
    Trigger,
}

impl StartBy {
    pub fn word(self) -> &'static str {
        match self {
            Self::Hand => "hand",
            Self::Schedule => "schedule",
            Self::Trigger => "trigger",
        }
    }
}

fn by_hand() -> Vec<StartBy> {
    vec![StartBy::Hand]
}

fn is_by_hand(by: &[StartBy]) -> bool {
    by == [StartBy::Hand]
}

fn default_timeout() -> u32 {
    DEFAULT_TIMEOUT
}

/// One node (flows.md section 2.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Node {
    Start {
        id: String,
        #[serde(default = "by_hand", skip_serializing_if = "is_by_hand")]
        by: Vec<StartBy>,
    },
    Workflow {
        id: String,
        workflow: String,
        goal: String,
    },
    Worker {
        id: String,
        worker: WorkerRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        prompt: String,
    },
    /// A worker that also has the text of one skill of the library (flows.md section 3.6).
    Skill {
        id: String,
        worker: WorkerRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        skill: String,
        prompt: String,
    },
    /// One built-in tool with arguments that stand here (flows.md section 3.5).
    Tool {
        id: String,
        tool: String,
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        args: Map<String, Value>,
    },
    Check {
        id: String,
        argv: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(default = "default_timeout")]
        timeout: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        env: Vec<String>,
    },
    Decision {
        id: String,
        field: String,
        op: Op,
        value: Scalar,
    },
    WaitOwner {
        id: String,
        text: String,
        buttons: Vec<String>,
    },
    Notify {
        id: String,
        text: String,
    },
    End {
        id: String,
        result: EndResult,
    },
}

impl Node {
    pub fn id(&self) -> &str {
        match self {
            Self::Start { id, .. } | Self::Workflow { id, .. } | Self::Worker { id, .. } | Self::Skill { id, .. } | Self::Tool { id, .. } | Self::Check { id, .. } | Self::Decision { id, .. } | Self::WaitOwner { id, .. } | Self::Notify { id, .. } | Self::End { id, .. } => id,
        }
    }

    /// The outcomes an edge can leave it on.
    pub fn outcomes(&self) -> Vec<&str> {
        match self {
            Self::Start { .. } | Self::Notify { .. } => vec!["ok"],
            Self::Workflow { .. } | Self::Worker { .. } | Self::Skill { .. } | Self::Tool { .. } | Self::Check { .. } => vec!["ok", "failed"],
            Self::Decision { .. } => vec!["yes", "no"],
            Self::WaitOwner { buttons, .. } => buttons.iter().map(String::as_str).collect(),
            Self::End { .. } => Vec::new(),
        }
    }

    /// The fields its output has, whoever runs it; `None` for a worker and a skill node, whose answer decides.
    pub fn fields(&self) -> Option<&'static [&'static str]> {
        match self {
            Self::Worker { .. } | Self::Skill { .. } => None,
            Self::Tool { .. } => Some(&["status"]),
            Self::Workflow { .. } => Some(&["run", "state", "done", "total"]),
            Self::Check { .. } => Some(&["outcome", "exit_code", "seconds"]),
            Self::Decision { .. } => Some(&["answer"]),
            Self::WaitOwner { .. } => Some(&["button"]),
            Self::Start { .. } | Self::Notify { .. } | Self::End { .. } => Some(&[]),
        }
    }

    /// The text of the node that references are put into, with the name of its field.
    pub fn template(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Workflow { goal, .. } => Some(("goal", goal)),
            Self::Worker { prompt, .. } | Self::Skill { prompt, .. } => Some(("prompt", prompt)),
            Self::WaitOwner { text, .. } | Self::Notify { text, .. } => Some(("text", text)),
            _ => None,
        }
    }

    /// The worker of a node that runs one, and its model.
    pub fn worker(&self) -> Option<(&WorkerRef, Option<&String>)> {
        match self {
            Self::Worker { worker, model, .. } | Self::Skill { worker, model, .. } => Some((worker, model.as_ref())),
            _ => None,
        }
    }

    pub fn skill(&self) -> Option<&str> {
        match self {
            Self::Skill { skill, .. } => Some(skill),
            _ => None,
        }
    }

    /// The command of a check node, by the type and the rules of a workflow's checks. The words are the definition's own: nothing is put into them.
    pub fn command(&self) -> Option<CheckCommand> {
        match self {
            Self::Check { id, argv, cwd, timeout, env } => Some(CheckCommand { name: id.clone(), argv: argv.clone(), cwd: cwd.clone(), timeout: *timeout, required: true, env: env.clone() }),
            _ => None,
        }
    }

    /// It does work of its own: it has a task in the run (flows.md section 2.8).
    pub fn works(&self) -> bool {
        matches!(self, Self::Workflow { .. } | Self::Worker { .. } | Self::Skill { .. } | Self::Tool { .. } | Self::Check { .. })
    }
}

fn ok() -> String {
    "ok".into()
}

fn is_ok(on: &str) -> bool {
    on == "ok"
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(default = "ok", skip_serializing_if = "is_ok")]
    pub on: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rounds: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct FlowDefinition {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Budget::is_empty")]
    pub budget: Budget,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct Raw {
    name: String,
    description: String,
    #[serde(default)]
    budget: Option<Value>,
    nodes: Vec<Value>,
    #[serde(default)]
    edges: Option<Vec<Value>>,
}

/// What a definition is checked against.
pub struct Known<'a> {
    pub profile: &'a dyn Fn(Kind, &str) -> bool,
    /// The workflow of a name, or why it cannot be a node (the end of the sentence: "there is no workflow `x`").
    pub workflow: &'a dyn Fn(&str) -> Result<Definition, String>,
    /// What is wrong with a call of a tool with these arguments, as the end of a sentence (`Engine::flow_tool_problem`).
    pub tool: &'a dyn Fn(&str, &Map<String, Value>) -> Option<String>,
    /// Whether the library has the skill, switched on.
    pub skill: &'a dyn Fn(&str) -> bool,
}

impl FlowDefinition {
    /// A file: the YAML, the types, then the rules. `stem` is the file name without `.yaml`.
    pub fn parse(text: &str, stem: &str, known: &Known) -> Result<Self, String> {
        let def = Self::from_json(&crate::workflow::yaml::parse(text)?, known)?;
        if def.name != stem {
            return Err(format!("name: `{}` must equal the file name `{stem}`", def.name));
        }
        Ok(def)
    }

    /// The JSON of a route: the same types, rules and sentences as a file.
    pub fn from_json(value: &Value, known: &Known) -> Result<Self, String> {
        let raw: Raw = Raw::deserialize(value).map_err(|e| e.to_string())?;
        let mut nodes = Vec::new();
        for (i, node) in raw.nodes.into_iter().enumerate() {
            let id = node.get("id").and_then(Value::as_str).map(|id| format!(" (`{}`)", super::check::shown(id))).unwrap_or_default();
            let mut node = serde_json::from_value::<Node>(node).map_err(|e| format!("node {}{id}: {e}", i + 1))?;
            // The file format has whole numbers only: another one is its text, which compares as the same number.
            if let Node::Decision { value, .. } = &mut node {
                if matches!(value, Scalar::Number(n) if n.as_i64().is_none()) {
                    *value = Scalar::Text(value.text());
                }
            }
            nodes.push(node);
        }
        let mut edges = Vec::new();
        for (i, edge) in raw.edges.unwrap_or_default().into_iter().enumerate() {
            edges.push(serde_json::from_value::<Edge>(edge).map_err(|e| format!("edge {}: {e}", i + 1))?);
        }
        let def = Self { name: raw.name, description: raw.description, budget: parse_budget(raw.budget)?, nodes, edges };
        def.check(known)?;
        Ok(def)
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id() == id)
    }

    pub fn start(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| matches!(n, Node::Start { .. }))
    }

    /// Why `by` does not start this flow (flows.md section 3.1).
    pub fn not_started_by(&self, by: StartBy) -> Option<String> {
        let Some(Node::Start { by: allowed, .. }) = self.start() else { return Some("the flow has no start node".into()) };
        let who = match by {
            StartBy::Hand => "hand",
            StartBy::Schedule => "a schedule",
            StartBy::Trigger => "a trigger",
        };
        (!allowed.contains(&by)).then(|| format!("the flow `{}` is not started by {who}: its start node allows {}", super::check::shown(&self.name), allowed.iter().map(|b| b.word()).collect::<Vec<_>>().join(", ")))
    }

    /// The edge that leaves `from` on `on`.
    pub fn edge(&self, from: &str, on: &str) -> Option<&Edge> {
        self.edges.iter().find(|e| e.from == from && e.on == on)
    }

    /// The fields other nodes read of `id`, each once, in the order they are named.
    pub fn wanted_fields(&self, id: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for r in self.nodes.iter().flat_map(super::template::refs_of) {
            if let super::Ref::Field(node, field) = r {
                if node == id && !out.contains(&field) {
                    out.push(field);
                }
            }
        }
        out
    }

    /// The pipeline definition of a flow's run (flows.md section 2.8): a step per worker or skill node with the node's id, the commands of the check
    /// nodes (the same command once), the budget. Never saved as a workflow, and not one: a workflow has one implementer step.
    pub fn as_run_definition(&self) -> Definition {
        let steps = self.nodes.iter().filter_map(|n| {
            let (worker, model) = n.worker()?;
            Some(Step {
                id: n.id().to_string(),
                role: Role::Implementer,
                worker: Some(worker.clone()),
                model: model.cloned(),
                gate: None,
                for_each: Some(ForEach::Task),
                parallel: None,
                on_changes: None,
                r#do: None,
                output: None,
                isolation: None,
                budget: Default::default(),
                hard: None,
                write_set: None,
                commit: None,
                remote: None,
                protect: Vec::new(),
            })
        });
        let mut checks: Vec<CheckCommand> = Vec::new();
        for c in self.nodes.iter().filter_map(Node::command) {
            if !checks.iter().any(|o| o.hash() == c.hash()) {
                checks.push(c);
            }
        }
        Definition { name: self.name.clone(), description: self.description.clone(), steps: steps.collect(), checks, budget: self.budget, team: Vec::new(), per_node: true }
    }
}
