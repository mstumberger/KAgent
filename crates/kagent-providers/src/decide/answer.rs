//! The strict reading of a decision model's answer (decision.md section 3). The answer is untrusted: what it says is checked against what
//! was asked, and an error names the question and never repeats the answer.

use std::collections::BTreeMap;

use anyhow::Context as _;
use serde_json::{Map, Value};

use super::{Answer, DecisionAnswers, DecisionRequest, Question};

pub(super) fn read(body: &Value, request: &DecisionRequest) -> anyhow::Result<DecisionAnswers> {
    let given = body.get("answers").and_then(Value::as_object).context("the decision model's answer has no `answers`")?;
    let input_tokens = body.pointer("/usage/input_tokens").and_then(Value::as_u64).context("the decision model's answer has no `usage.input_tokens`")?;
    let mut answers = BTreeMap::new();
    for (id, question) in &request.questions {
        let one = given.get(id).ok_or("is missing").and_then(|a| one(a, question)).map_err(|why| anyhow::anyhow!("the decision model's answer for {id} {why}"))?;
        answers.insert(id.clone(), one);
    }
    Ok(DecisionAnswers { answers, input_tokens })
}

/// A JSON number within 0 to `max`; text ("NaN") is none.
fn within(v: Option<&Value>, max: f64) -> Option<f64> {
    v?.as_f64().filter(|n| n.is_finite() && (0.0..=max).contains(n))
}

fn one(a: &Value, question: &Question) -> Result<Answer, &'static str> {
    let is = |wire: &str| if a.get("type").and_then(Value::as_str) == Some(wire) { Ok(()) } else { Err("is not of the type that was asked") };
    let confidence = || within(a.get("confidence"), 1.0).ok_or("has no confidence within 0 to 1");
    let probabilities = || a.get("probabilities").and_then(Value::as_object).ok_or("has no probabilities");
    match question {
        Question::Choice { options, .. } => {
            is("choice")?;
            let choice = a.get("choice").and_then(Value::as_str).filter(|c| options.contains_key(*c)).ok_or("is not one of the options")?;
            let mut out = BTreeMap::new();
            for (option, p) in probabilities()? {
                if !options.contains_key(option) {
                    return Err("has a probability of an option that was not asked");
                }
                out.insert(option.clone(), within(Some(p), 1.0).ok_or("has a probability outside 0 to 1")?);
            }
            Ok(Answer::Choice { choice: choice.to_string(), probabilities: out, confidence: confidence()? })
        }
        Question::YesNo { .. } => {
            is("noul")?;
            Ok(Answer::YesNo { yes: within(a.get("noul"), 1.0).ok_or("has no probability within 0 to 1")? })
        }
        Question::Level { levels, .. } => {
            is("score")?;
            let level = within(a.get("score"), (levels.len() - 1) as f64).ok_or("has no level within the levels asked")?;
            Ok(Answer::Level { level, probabilities: by_level(probabilities()?, levels.len())?, confidence: confidence()? })
        }
    }
}

/// `{"0": p, "1": p}` as a list: exactly one probability for each level.
fn by_level(given: &Map<String, Value>, levels: usize) -> Result<Vec<f64>, &'static str> {
    if given.len() != levels {
        return Err("does not have one probability for each level");
    }
    (0..levels).map(|i| given.get(&i.to_string()).ok_or("does not have one probability for each level").and_then(|p| within(Some(p), 1.0).ok_or("has a probability outside 0 to 1"))).collect()
}
