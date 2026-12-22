//! `send_text_content`, `send_reasoning`, `send_image_content`,
//! `send_audio_content`, `send_refusal`, `send_structured_decision`
//! and `send_notification`: one chunk, said by a puppet of the calling
//! agent's own in the run it is in.
//!
//! A puppet says nothing of its own. Each of these has it say one
//! chunk, which is then in its log as any agent's is, and reaches
//! whoever watches the run.
//!
//! The rules:
//!
//! 1. **An agent reaches only its own puppets**: see
//!    [`puppets`](crate::puppets).
//! 2. **Every one is said in a run.** A puppet that is in no run is
//!    the tool's error, and nothing is said. A lazy puppet in no run
//!    has no stream open either, which is the same error sooner.
//! 3. **A chunk is one the puppet takes, or it is not sent.** Each is
//!    built as the chunk it is, so one that cannot be is the tool's
//!    error here, and is never sent to be refused there.
//! 4. **A notification is never fatal.** A fatal one is a run's last
//!    word, and no tool here says it.
//! 5. **A structured decision is said only as the answer to one.**
//!    The puppet's run is one a structured decision started; `key`
//!    names a decision the run was handed, the one that started it or
//!    one that joined it; the answers are answers to that decision's
//!    questions, as [`decision`](crate::decision) holds them; and they
//!    are said once, under that key. Anything else is the tool's
//!    error, and nothing is said. The others are said in a run of any
//!    kind.
//! 6. **None of them ends the run.** A structured decision's answer
//!    is what its run was for, and the run is still open after it.

use diverge_sdk::container_proxy::inside::agent::run::request::Request;
use diverge_sdk::provider::endpoints::containers::agents::run::server::response::AgenticLoopChunk;
use puppeteer_agent_library::protocol::Down;
use rmcp::model::JsonObject;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::reached;
use crate::decision;
use crate::link::Link;
use crate::puppets::Owner;
use crate::state::Shared;

/// The parameters of `send_text_content`, `send_reasoning` and
/// `send_refusal`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Text {
    /// The puppet's template, by its id, as `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
    /// The text the puppet says.
    pub text: String,
}

/// The parameters of `send_image_content` and `send_audio_content`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Media {
    /// The puppet's template, by its id, as `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
    /// The image's or the audio's bytes, in base64.
    pub data: String,
    /// What they are, as a media type: `image/png`, `audio/wav`.
    pub mime_type: String,
}

/// `send_structured_decision`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    /// The puppet's template, by its id, as `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
    /// The decision answered, by its `key`, as `read_messages` gives it.
    pub key: String,
    /// The puppet's answer to every question it was asked, and to no
    /// other, by the question's `id`, each as probabilities from 0 to
    /// 1; a choice's sum to 1, and a score's do. A yes or no:
    /// `{"noul": 0.8}`, how likely yes is. A choice:
    /// `{"probabilities": {"red": 0.7, "blue": 0.3}}`, one for every
    /// option, by its value. A score:
    /// `{"probabilities": [0.1, 0.2, 0.7]}`, one for every level, in
    /// order.
    pub decisions: JsonObject,
}

/// `send_notification`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Notification {
    /// The puppet's template, by its id, as `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
    /// What the notification says: any JSON.
    pub message: Value,
}

/// The chunk `stated` is, of the type `kind`: rule 3. What is built
/// must be the chunk it was meant as, and no other.
fn chunk(kind: &str, mut stated: Value) -> Result<AgenticLoopChunk, String> {
    stated["type"] = json!(kind);
    let chunk: AgenticLoopChunk = serde_json::from_value(stated).map_err(|error| format!("that is not what a puppet can say: {error}"))?;
    match serde_json::to_value(&chunk) {
        Ok(built) if built["type"] == kind => Ok(chunk),
        _ => Err("that is not what a puppet can say".to_string()),
    }
}

/// Have the calling agent's puppet say `chunk` in the run it is in:
/// rules 1 and 2. The answer is `sent`, true.
async fn say(state: &Shared, owner: Owner, template: &str, index: u64, chunk: Result<AgenticLoopChunk, String>) -> Result<Value, String> {
    let chunk = Box::new(chunk?);
    let link = reached(state, &owner, template, index).await?;
    let Some(run) = link.run() else {
        return Err(format!("the puppet {index} of the template {} is in no run, and a puppet says something only in one: nothing was said", template.trim()));
    };
    link.command(|id| Down::Emit { id, run, chunk }).await?;
    Ok(json!({ "sent": true }))
}

/// `send_text_content`: text the puppet says.
pub async fn text_content(state: &Shared, owner: Owner, parameters: Text) -> Result<Value, String> {
    say(state, owner, &parameters.template, parameters.index, chunk("assistant_text_content", json!({ "text": parameters.text }))).await
}

/// `send_reasoning`: the puppet's reasoning, as text.
pub async fn reasoning(state: &Shared, owner: Owner, parameters: Text) -> Result<Value, String> {
    say(state, owner, &parameters.template, parameters.index, chunk("assistant_reasoning", json!({ "text": parameters.text }))).await
}

/// `send_refusal`: the puppet's refusal, as text.
pub async fn refusal(state: &Shared, owner: Owner, parameters: Text) -> Result<Value, String> {
    say(state, owner, &parameters.template, parameters.index, chunk("assistant_refusal", json!({ "text": parameters.text }))).await
}

/// `send_image_content`: an image the puppet produces.
pub async fn image_content(state: &Shared, owner: Owner, parameters: Media) -> Result<Value, String> {
    say(state, owner, &parameters.template, parameters.index, chunk("assistant_image_content", json!({ "data": parameters.data, "mimeType": parameters.mime_type }))).await
}

/// `send_audio_content`: audio the puppet produces.
pub async fn audio_content(state: &Shared, owner: Owner, parameters: Media) -> Result<Value, String> {
    say(state, owner, &parameters.template, parameters.index, chunk("assistant_audio_content", json!({ "data": parameters.data, "mimeType": parameters.mime_type }))).await
}

/// `send_structured_decision`: the puppet's answers to the decision
/// it was handed. Rule 5.
pub async fn structured_decision(state: &Shared, owner: Owner, parameters: Decision) -> Result<Value, String> {
    let link = reached(state, &owner, &parameters.template, parameters.index).await?;
    decide(&link, parameters).await
}

/// [`structured_decision`], of the puppet whose stream is `link`. The
/// rules, each the tool's error with nothing said:
///
/// 1. The puppet is in a run.
/// 2. The run is one a structured decision started.
/// 3. `key` names a decision the run was handed.
/// 4. That decision has not been answered already.
/// 5. The answers are answers to its questions.
async fn decide(link: &Link, parameters: Decision) -> Result<Value, String> {
    let puppet = format!("the puppet {} of the template {}", parameters.index, parameters.template.trim());
    let key = parameters.key.as_str();
    // Rule 1.
    let Some(running) = link.running() else {
        return Err(format!("{puppet} is in no run, and a structured decision is answered only in the run it was handed in: nothing was said"));
    };
    // Rule 2.
    if !matches!(running.request, Request::StructuredDecisions(_)) {
        return Err(format!("{puppet} is in a run of the kind `{}`, and was handed no structured decision to answer: nothing was said", running.kind()));
    }
    // Rule 3.
    let handed = running.handed();
    let Some(asked) = handed.iter().find(|decision| decision.key == key) else {
        let keys = handed.iter().map(|decision| format!("`{}`", decision.key)).collect::<Vec<_>>().join(", ");
        return Err(format!("{puppet} was handed no structured decision with the key `{key}` in its run: it was handed {keys}. Nothing was said"));
    };
    // Rule 4.
    if running.answered.iter().any(|answered| answered == key) {
        return Err(format!("{puppet} has answered the structured decision `{key}` already, and a decision is answered once: nothing was said"));
    }
    // Rule 5.
    decision::validate(&asked.questions, &parameters.decisions).map_err(|why| format!("that is no answer to the structured decision `{key}` {puppet} was handed, and nothing was said: {why}"))?;
    let chunk = Box::new(chunk("structured_decisions_response", json!({ "key": key, "decisions": parameters.decisions }))?);
    let run = running.id;
    link.command(|id| Down::Emit { id, run: run.clone(), chunk }).await?;
    link.answered(&run, key);
    Ok(json!({ "sent": true }))
}

/// `send_notification`: a note in the puppet's run. Rule 4.
pub async fn notification(state: &Shared, owner: Owner, parameters: Notification) -> Result<Value, String> {
    say(state, owner, &parameters.template, parameters.index, chunk("notification", json!({ "is_fatal": false, "message": parameters.message }))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_the_chunk_it_is_meant_as() {
        let media = json!({ "data": "aGk=", "mimeType": "image/png" });
        let decisions = json!({ "decisions": { "ship": { "noul": 0.8 }, "colour": { "probabilities": { "red": 0.7, "blue": 0.3 } }, "quality": { "probabilities": [0.1, 0.2, 0.7] } } });
        for (kind, stated) in [
            ("assistant_text_content", json!({ "text": "hello" })),
            ("assistant_reasoning", json!({ "text": "because" })),
            ("assistant_refusal", json!({ "text": "no" })),
            ("assistant_image_content", media.clone()),
            ("assistant_audio_content", json!({ "data": "aGk=", "mimeType": "audio/wav" })),
            ("structured_decisions_response", decisions),
            ("notification", json!({ "is_fatal": false, "message": { "kind": "note", "said": [1, 2] } })),
        ] {
            let built = serde_json::to_value(chunk(kind, stated.clone()).unwrap_or_else(|why| panic!("{kind}: {why}"))).expect("JSON");
            assert_eq!(built["type"], kind);
            // Everything stated is in what is said.
            for (member, value) in stated.as_object().expect("an object") {
                assert_eq!(&built[member], value, "{kind}: {member}");
            }
        }
        // What cannot be the chunk is refused here, and never sent.
        assert!(chunk("assistant_text_content", json!({})).is_err());
        assert!(chunk("structured_decisions_response", json!({ "decisions": { "ship": { "noul": "yes" } } })).is_err());
        assert!(chunk("nothing", json!({ "text": "hello" })).is_err());
    }

    #[test]
    fn the_parameters_are_read() {
        assert!(serde_json::from_value::<Text>(json!({ "template": "t", "index": 0, "text": "hello" })).is_ok());
        assert!(serde_json::from_value::<Text>(json!({ "template": "t", "index": 0 })).is_err());
        assert!(serde_json::from_value::<Media>(json!({ "template": "t", "index": 0, "data": "aGk=", "mime_type": "image/png" })).is_ok());
        assert!(serde_json::from_value::<Media>(json!({ "template": "t", "index": 0, "data": "aGk=" })).is_err());
        assert!(serde_json::from_value::<Decision>(json!({ "template": "t", "index": 0, "key": "k", "decisions": { "ship": { "noul": 0.5 } } })).is_ok());
        assert!(serde_json::from_value::<Decision>(json!({ "template": "t", "index": 0, "key": "k", "decisions": [] })).is_err());
        // The decision answered is named.
        assert!(serde_json::from_value::<Decision>(json!({ "template": "t", "index": 0, "decisions": { "ship": { "noul": 0.5 } } })).is_err());
        assert!(serde_json::from_value::<Notification>(json!({ "template": "t", "index": 0, "message": "anything" })).is_ok());
        // A notification is never fatal: there is no way to say so.
        assert!(serde_json::from_value::<Notification>(json!({ "template": "t", "index": 0, "message": "x", "is_fatal": true })).is_err());
    }

    #[test]
    fn a_structured_decision_is_said_only_as_the_answer_to_one() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let (link, mut commands) = Link::new();
            let deciding_on = |key: &str, decisions: Value| serde_json::from_value::<Decision>(json!({ "template": "t", "index": 0, "key": key, "decisions": decisions })).expect("parameters");
            let deciding = |decisions: Value| deciding_on("k", decisions);
            let good = json!({ "ship": { "noul": 0.8 } });
            // In no run, and in a run that is no decision's: nothing is said.
            link.heard(&json!({ "type": "hello", "mode": "eager", "run": null }).to_string());
            assert!(decide(&link, deciding(good.clone())).await.is_err_and(|why| why.contains("is in no run")));
            link.heard(&json!({ "type": "run", "id": "c", "request": { "type": "chat", "messages": [] } }).to_string());
            assert!(decide(&link, deciding(good.clone())).await.is_err_and(|why| why.contains("of the kind `chat`")));
            // In a decision's run: what is no answer to it is not said.
            link.heard(&json!({ "type": "ended", "run": "c", "cause": "end" }).to_string());
            link.heard(&json!({ "type": "run", "id": "d", "request": { "type": "structured_decisions", "key": "k", "content": [], "questions": [{ "type": "noul", "id": "ship", "instructions": [] }] } }).to_string());
            assert_eq!(link.running().expect("a run").kind(), "structured_decisions");
            assert!(decide(&link, deciding(json!({ "ship": { "noul": 2 } }))).await.is_err_and(|why| why.contains("a probability is from 0 to 1")));
            assert!(decide(&link, deciding(json!({}))).await.is_err_and(|why| why.contains("no answer to the question `ship`")));
            assert!(commands.try_recv().is_err());
            // An answer to it is said, once.
            let puppet = async {
                let said = serde_json::to_value(commands.recv().await.expect("a command")).expect("JSON");
                assert_eq!((said["type"].clone(), said["run"].clone(), said["chunk"]["type"].clone(), said["chunk"]["key"].clone(), said["chunk"]["decisions"]["ship"]["noul"].clone()), (json!("emit"), json!("d"), json!("structured_decisions_response"), json!("k"), json!(0.8)));
                link.heard(&json!({ "type": "answer", "id": said["id"], "ok": null }).to_string());
            };
            let (sent, ()) = tokio::join!(decide(&link, deciding(good.clone())), puppet);
            assert_eq!(sent, Ok(json!({ "sent": true })));
            assert!(decide(&link, deciding(good.clone())).await.is_err_and(|why| why.contains("answered once")));
            // A key the run was not handed is not answered.
            assert!(decide(&link, deciding_on("other", good.clone())).await.is_err_and(|why| why.contains("no structured decision with the key `other`")));
            // A decision that joined the run is answered under its own key, against its own questions.
            link.heard(&json!({ "type": "decided", "run": "d", "decision": { "key": "k2", "content": [], "questions": [{ "type": "noul", "id": "merge", "instructions": [] }] } }).to_string());
            assert!(decide(&link, deciding_on("k2", good)).await.is_err_and(|why| why.contains("`ship`, which is none of the questions")));
            let puppet = async {
                let said = serde_json::to_value(commands.recv().await.expect("a command")).expect("JSON");
                assert_eq!(said["chunk"]["key"], "k2");
                link.heard(&json!({ "type": "answer", "id": said["id"], "ok": null }).to_string());
            };
            let (sent, ()) = tokio::join!(decide(&link, deciding_on("k2", json!({ "merge": { "noul": 0.1 } }))), puppet);
            assert_eq!(sent, Ok(json!({ "sent": true })));
        });
    }
}
