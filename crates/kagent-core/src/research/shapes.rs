//! The fixed instructions of a research's model requests and the shapes of their answers (research.md section 2).

use serde::Deserialize;
use serde_json::{json, Value};

pub const PLAN: &str = "You plan a web research. Split the question into 2 to 6 sub-questions that together answer it, each with 1 to 3 short search queries, in the language most sources are written in.";
pub const READ: &str = "You read one web page for a research. Take out up to 8 statements that help to answer the sub-questions. For each: subQuestion (its number), claim (one sentence of yours, in the language of the question) and quote (20 to 300 characters copied from the page exactly, letter by letter, that say what the claim says; never shortened with dots, never joined from two places). A page that says nothing useful gives an empty list.";
pub const GAPS: &str = "You check a web research. Given the question, the sub-questions and the claims found so far, name what is still missing, as up to 4 new short search queries. When nothing important is missing the list is empty.";
pub const WRITE: &str = "You write the report of a web research, in the language of the question. Use only the numbered claims. answer: 1 to 4 sentences that answer the question. findings: sections with short points. disagree: where sources contradict each other, name both numbers. Every point has claims, the numbers it rests on. Write no address, no link and no citation mark in a text. Say plainly when the claims do not answer the question.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub sub_questions: Vec<SubQuestion>,
}

#[derive(Deserialize)]
pub struct SubQuestion {
    pub question: String,
    #[serde(default)]
    pub queries: Vec<String>,
}

#[derive(Deserialize)]
pub struct Read {
    pub claims: Vec<ReadClaim>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadClaim {
    pub sub_question: usize,
    pub claim: String,
    pub quote: String,
}

#[derive(Deserialize)]
pub struct Gaps {
    pub queries: Vec<String>,
}

pub fn plan_shape() -> Value {
    json!({"type":"object","required":["subQuestions"],"properties":{"subQuestions":{"type":"array","items":{"type":"object","required":["question","queries"],"properties":{"question":{"type":"string"},"queries":{"type":"array","items":{"type":"string"}}}}}}})
}

pub fn read_shape() -> Value {
    json!({"type":"object","required":["claims"],"properties":{"claims":{"type":"array","items":{"type":"object","required":["subQuestion","claim","quote"],"properties":{"subQuestion":{"type":"integer"},"claim":{"type":"string"},"quote":{"type":"string"}}}}}})
}

pub fn gaps_shape() -> Value {
    json!({"type":"object","required":["queries"],"properties":{"queries":{"type":"array","items":{"type":"string"}}}})
}

pub fn report_shape() -> Value {
    let point = json!({"type":"object","required":["text","claims"],"properties":{"text":{"type":"string"},"claims":{"type":"array","items":{"type":"integer"}}}});
    let points = json!({"type":"array","items":point});
    json!({"type":"object","required":["answer","findings","disagree"],"properties":{"answer":points,"disagree":points,"findings":{"type":"array","items":{"type":"object","required":["title","points"],"properties":{"title":{"type":"string"},"points":points}}}}})
}
