//! A structured decision's answers, held to its questions.
//!
//! The civilization takes whatever an agent answers a decision with: it
//! keeps probabilities that do not sum to one, a key that is no
//! option's, and more or fewer than a question has levels. A puppet
//! answers a decision only with what is an answer to it, so the
//! answers are held to the questions here, before any is said.
//!
//! The rules:
//!
//! 1. **Every question is answered, and nothing else is.** There is
//!    an answer under each question's `id`, and none under any other.
//! 2. **An answer is of its question's kind.**
//!
//!    | question | answer |
//!    |---|---|
//!    | noul | `{"noul": 0.8}`: one probability, that the answer is yes |
//!    | choice | `{"probabilities": {"red": 0.7, "blue": 0.3}}`: one for every option, by its value, and for nothing else |
//!    | score | `{"probabilities": [0.1, 0.2, 0.7]}`: one for every level, in order, no more and no fewer |
//! 3. **A probability is from 0 to 1.**
//! 4. **A choice's probabilities sum to 1, and a score's do**, to
//!    within [`WITHIN`]: thirds written to a few places still sum.

use diverge_sdk::shared::containers::structured_decisions::{Answer, Question};
use rmcp::model::JsonObject;
use rust_decimal::Decimal;

/// How far a sum of probabilities may be from 1: one millionth.
const WITHIN: Decimal = Decimal::from_parts(1, 0, 0, false, 6);

/// What is wrong with a probability, or nothing: rule 3.
fn probable(what: &str, probability: Decimal) -> Result<(), String> {
    if probability < Decimal::ZERO || probability > Decimal::ONE {
        return Err(format!("{what} is {probability}, and a probability is from 0 to 1"));
    }
    Ok(())
}

/// What is wrong with probabilities that are to sum to 1, or nothing:
/// rules 3 and 4.
fn whole<'a>(what: &str, probabilities: impl Iterator<Item = &'a Decimal>) -> Result<(), String> {
    let mut sum = Decimal::ZERO;
    for probability in probabilities {
        probable(&format!("a probability of {what}"), *probability)?;
        sum = sum.saturating_add(*probability);
    }
    if (sum - Decimal::ONE).abs() > WITHIN {
        return Err(format!("the probabilities of {what} sum to {sum}, and they sum to 1"));
    }
    Ok(())
}

/// What is wrong with `answer` as an answer to `question`, or
/// nothing: rules 2 to 4.
fn answers(question: &Question, answer: &Answer) -> Result<(), String> {
    let id = question.id();
    match (question, answer) {
        (Question::Noul { .. }, Answer::Noul(noul)) => probable(&format!("the answer to `{id}`"), noul.noul),
        (Question::Choice { options, .. }, Answer::Choice(choice)) => {
            if let Some(option) = options.iter().find(|option| !choice.probabilities.contains_key(&option.value)) {
                return Err(format!("the answer to `{id}` has no probability for its option {:?}", option.value));
            }
            if let Some(value) = choice.probabilities.keys().find(|value| !options.iter().any(|option| &option.value == *value)) {
                return Err(format!("the answer to `{id}` has a probability for {value:?}, which is none of its options"));
            }
            whole(&format!("the answer to `{id}`"), choice.probabilities.values())
        }
        (Question::Score { levels, .. }, Answer::Score(score)) => {
            if score.probabilities.len() != levels.len() {
                return Err(format!("the answer to `{id}` has {} probabilities, and the question has {} levels", score.probabilities.len(), levels.len()));
            }
            whole(&format!("the answer to `{id}`"), score.probabilities.iter())
        }
        (Question::Noul { .. }, _) => Err(format!("`{id}` is a yes or no, and its answer is `{{\"noul\": …}}`")),
        (Question::Choice { .. }, _) => Err(format!("`{id}` is a choice, and its answer is `{{\"probabilities\": {{…}}}}`, one for every option by its value")),
        (Question::Score { .. }, _) => Err(format!("`{id}` is a score, and its answer is `{{\"probabilities\": […]}}`, one for every level in order")),
    }
}

/// What is wrong with `decisions` as the answers to `questions`, or
/// nothing: every rule.
pub fn validate(questions: &[Question], decisions: &JsonObject) -> Result<(), String> {
    // Rule 1.
    if let Some(id) = decisions.keys().find(|id| !questions.iter().any(|question| question.id() == id.as_str())) {
        return Err(format!("`decisions` answers `{id}`, which is none of the questions the puppet was asked: they are {}", questions.iter().map(|question| format!("`{}`", question.id())).collect::<Vec<_>>().join(", ")));
    }
    for question in questions {
        let id = question.id();
        let stated = decisions.get(id).ok_or_else(|| format!("`decisions` has no answer to the question `{id}`"))?;
        let answer = serde_json::from_value::<Answer>(stated.clone()).map_err(|_| format!("the answer to `{id}` is no answer: it is `{{\"noul\": …}}` for a yes or no, `{{\"probabilities\": {{…}}}}` for a choice, or `{{\"probabilities\": […]}}` for a score, with numbers"))?;
        answers(question, &answer)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A yes or no, a choice of two and a score of three.
    fn questions() -> Vec<Question> {
        serde_json::from_value(json!([
            { "type": "noul", "id": "ship", "instructions": [] },
            { "type": "choice", "id": "colour", "instructions": [], "options": [{ "value": "red" }, { "value": "blue" }] },
            { "type": "score", "id": "quality", "instructions": [], "levels": [[], [], []] },
        ]))
        .expect("three questions")
    }

    /// Whether those answers are held to be answers to [`questions`].
    fn held(decisions: serde_json::Value) -> Result<(), String> {
        validate(&questions(), decisions.as_object().expect("an object"))
    }

    #[test]
    fn answers_of_their_questions_are_taken() {
        assert_eq!(held(json!({ "ship": { "noul": 0.8 }, "colour": { "probabilities": { "red": 0.7, "blue": 0.3 } }, "quality": { "probabilities": [0.1, 0.2, 0.7] } })), Ok(()));
        // The ends of the range, and thirds written short.
        assert_eq!(held(json!({ "ship": { "noul": 1 }, "colour": { "probabilities": { "blue": 1, "red": 0 } }, "quality": { "probabilities": [0.3333333, 0.3333333, 0.3333334] } })), Ok(()));
    }

    #[test]
    fn anything_else_is_refused_with_which_question() {
        let good = json!({ "ship": { "noul": 0.8 }, "colour": { "probabilities": { "red": 0.7, "blue": 0.3 } }, "quality": { "probabilities": [0.1, 0.2, 0.7] } });
        let with = |id: &str, answer: serde_json::Value| {
            let mut decisions = good.clone();
            decisions[id] = answer;
            held(decisions).expect_err("refused")
        };
        // Rule 1: one missing, and one that was not asked.
        assert!(held(json!({ "ship": { "noul": 0.8 } })).is_err_and(|why| why.contains("no answer to the question `colour`")));
        assert!(with("other", json!({ "noul": 0.5 })).contains("`other`, which is none of the questions"));
        // Rule 2: of another kind, and no answer at all.
        assert!(with("ship", json!({ "probabilities": [1] })).contains("`ship` is a yes or no"));
        assert!(with("colour", json!({ "noul": 0.5 })).contains("`colour` is a choice"));
        assert!(with("quality", json!({ "probabilities": { "a": 1 } })).contains("`quality` is a score"));
        assert!(with("ship", json!({ "noul": "yes" })).contains("the answer to `ship` is no answer"));
        // A choice's options, all and only; a score's levels, as many.
        assert!(with("colour", json!({ "probabilities": { "red": 1 } })).contains("no probability for its option \"blue\""));
        assert!(with("colour", json!({ "probabilities": { "red": 0.5, "blue": 0.3, "green": 0.2 } })).contains("\"green\", which is none of its options"));
        assert!(with("quality", json!({ "probabilities": [0.5, 0.5] })).contains("has 2 probabilities, and the question has 3 levels"));
        // Rules 3 and 4.
        assert!(with("ship", json!({ "noul": 1.5 })).contains("a probability is from 0 to 1"));
        assert!(with("colour", json!({ "probabilities": { "red": 1.2, "blue": -0.2 } })).contains("a probability is from 0 to 1"));
        assert!(with("quality", json!({ "probabilities": [0.1, 0.2, 0.3] })).contains("sum to 0.6, and they sum to 1"));
    }
}
