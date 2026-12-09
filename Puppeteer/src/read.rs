//! `read_messages`: what a puppet of the calling agent's own was
//! handed, read from its queue.
//!
//! The rules:
//!
//! 1. **An agent reads only its own puppets' queues**: see
//!    [`puppets`](crate::puppets).
//! 2. **A queue is read first in, first out, and each thing in it
//!    once**: see [`queue`](crate::queue). `count` is how many are
//!    read at most, 1 where absent.
//! 3. **A queue is read whether or not its puppet is reached.** It is
//!    in this tool's database, and not the puppet's.
//! 4. **A puppet says a thing back as it is read, where it is still
//!    in the run the thing came in**: a message's parts, each under
//!    the message's key, or a decision's one chunk. That is where the
//!    puppet's log has what it was handed, and what whoever sent it
//!    and watches is answered with first. Nothing is said back before
//!    it is read. What came in a run that is over is read all the
//!    same, and said back nowhere.

use diverge_sdk::provider::endpoints::containers::agents::run::server::response::AgenticLoopChunk;
use puppeteer_agent_library::protocol::Down;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::link::Link;
use crate::puppets::Owner;
use crate::queue::{self, Taken};
use crate::state::Shared;

/// `read_messages`' parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    /// The puppet's template, by its id, as `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
    /// How many to read at most, the first that came first: at least
    /// 1. Absent, 1.
    #[serde(default)]
    pub count: Option<u64>,
}

/// Have the puppet whose stream is `link` say `taken` back, where it
/// is still in the run it came in: rule 4. Whether it was said.
async fn said_back(link: Option<&Link>, taken: &Taken) -> bool {
    let Some(link) = link.filter(|link| link.run().as_deref() == Some(taken.run.as_str())) else {
        return false;
    };
    for chunk in taken.item.said_back() {
        let chunk: Box<AgenticLoopChunk> = Box::new(chunk);
        if link.command(|id| Down::Emit { id, run: taken.run.clone(), chunk }).await.is_err() {
            return false;
        }
    }
    true
}

/// One thing read, as the answer states it: what it is, as it was
/// handed; `received`, when; and `in_run`, whether the puppet is
/// still in the run it came in, and said it back there.
fn stated(taken: &Taken, in_run: bool) -> Result<Value, String> {
    let mut stated = serde_json::to_value(&taken.item).map_err(|error| error.to_string())?;
    stated["received"] = json!(taken.received);
    stated["in_run"] = json!(in_run);
    Ok(stated)
}

/// `read_messages`: the next things in the queue of the calling
/// agent's puppet, as `messages`, and `remaining`, how many the queue
/// holds after them.
pub async fn read_messages(state: &Shared, owner: Owner, parameters: Read) -> Result<Value, String> {
    let count = match parameters.count {
        Some(0) => return Err("`count` is at least 1: nothing was read".to_string()),
        Some(count) => count,
        None => 1,
    };
    // Rule 1.
    let template = parameters.template.trim();
    let kept = state.store.one(&state.client, &owner, template, parameters.index).await?.ok_or_else(|| format!("this agent has no puppet {} of the template {template}: `list_puppets` lists the ones it has", parameters.index))?;
    let key = (kept.template, parameters.index);
    let pool = state.store.pool(&state.client).await?;
    // Rules 2 and 3.
    let taken = queue::take(pool, &key, count).await?;
    // Rule 4.
    let link = state.links.of(&key);
    let mut messages = Vec::with_capacity(taken.len());
    for taken in &taken {
        messages.push(stated(taken, said_back(link.as_deref(), taken).await)?);
    }
    Ok(json!({ "messages": messages, "remaining": queue::waiting(pool, &key).await? }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameters_are_read() {
        assert!(serde_json::from_value::<Read>(json!({ "template": "t", "index": 0 })).is_ok_and(|read| read.count.is_none()));
        assert!(serde_json::from_value::<Read>(json!({ "template": "t", "index": 0, "count": 5 })).is_ok_and(|read| read.count == Some(5)));
        assert!(serde_json::from_value::<Read>(json!({ "index": 0 })).is_err());
        assert!(serde_json::from_value::<Read>(json!({ "template": "t", "index": 0, "all": true })).is_err());
    }

    fn taken(run: &str) -> Taken {
        let item = serde_json::from_value(json!({ "type": "chat", "key": "k", "content": [{ "type": "text", "text": "one" }, { "type": "text", "text": "two" }] })).expect("a message");
        Taken { run: run.to_string(), item, received: 7 }
    }

    #[test]
    fn a_thing_read_is_stated_as_it_was_handed() {
        assert_eq!(stated(&taken("r"), true), Ok(json!({ "type": "chat", "key": "k", "content": [{ "type": "text", "text": "one" }, { "type": "text", "text": "two" }], "received": 7, "in_run": true })));
    }

    #[test]
    fn a_thing_is_said_back_only_in_the_run_it_came_in() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let (link, mut commands) = Link::new();
            // A puppet that is not reached, and one in no run, say nothing.
            assert!(!said_back(None, &taken("r")).await);
            link.heard(&json!({ "type": "hello", "mode": "eager", "run": null }).to_string());
            assert!(!said_back(Some(&link), &taken("r")).await);
            // Nor one in another run than the thing came in.
            link.heard(&json!({ "type": "run", "id": "r", "request": { "type": "autonomous" } }).to_string());
            assert!(!said_back(Some(&link), &taken("earlier")).await);
            assert!(commands.try_recv().is_err());
            // In its run, each part is said, in order, under the message's key.
            let puppet = async {
                for text in ["one", "two"] {
                    let said = serde_json::to_value(commands.recv().await.expect("a command")).expect("JSON");
                    assert_eq!((said["type"].clone(), said["run"].clone(), said["chunk"].clone()), (json!("emit"), json!("r"), json!({ "type": "user_text_content", "key": "k", "text": text })));
                    link.heard(&json!({ "type": "answer", "id": said["id"], "ok": null }).to_string());
                }
            };
            let read = taken("r");
            let (said, ()) = tokio::join!(said_back(Some(&link), &read), puppet);
            assert!(said);
        });
    }
}
