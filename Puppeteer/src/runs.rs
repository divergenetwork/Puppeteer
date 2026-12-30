//! `end_run`, `start_autonomous_run` and `kill_puppet`: a run of a
//! puppet of the calling agent's own, ended, one of the puppet's own
//! begun, and the puppet itself killed.
//!
//! The rules:
//!
//! 1. **An agent reaches only its own puppets**: see
//!    [`puppets`](crate::puppets).
//! 2. **A run stays open until it is ended here.** A puppet ends none
//!    itself. `end_run` ends the run the puppet is in, and one that is
//!    in none is its error.
//! 3. **Only the eager puppet begins a run of its own**, and only from
//!    no run. A lazy puppet, and a puppet that is in a run already,
//!    are `start_autonomous_run`'s error, and the puppet is asked
//!    nothing.
//! 4. **`start_autonomous_run` answers when the run has begun**, and
//!    not before. It waits for as long as that takes, with no time
//!    limit: the puppet answers when a run begins. Where the run that
//!    begins is another, a message's or a decision's that came first,
//!    or where the puppet could not ask for one, that is its error:
//!    the puppet is in no run of its own.
//! 5. **`kill_puppet` ends a puppet's program, and deletes nothing.**
//!    The container ends with the program, and the civilization takes it as
//!    it takes any container that exited on its own: an eager puppet
//!    is started again, and a lazy one is down until it is next handed
//!    something. The puppet decides whether it is killed: in a run,
//!    only with a notification, which it says in that run as a fatal
//!    one; in no run, only with none. Anything else is its error, and
//!    it lives. Once it has answered that it is dying, this tool ends
//!    its stream, and the puppet's program ends there.

use puppeteer_agent_library::Mode;
use puppeteer_agent_library::protocol::Down;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::reached;
use crate::link::{ENDED, Link};
use crate::puppets::Owner;
use crate::state::Shared;
use crate::tools::One;

/// `kill_puppet`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Kill {
    /// The puppet's template, by its id.
    pub template: String,
    /// The puppet's index.
    pub index: u64,
    /// What the puppet's fatal notification says, in the run it is in:
    /// any JSON but `null`. Required for a puppet in a run, and not
    /// taken for one in none.
    #[serde(default)]
    pub notification: Option<Value>,
}

/// A puppet, in words, for an error to name.
fn called(parameters: &One) -> String {
    format!("the puppet {} of the template {}", parameters.index, parameters.template.trim())
}

/// `end_run`: the run the calling agent's puppet is in, ended. Its
/// stream ends there, and the puppet is in no run. Rule 2. The answer
/// is `ended`, true.
pub async fn end(state: &Shared, owner: Owner, parameters: One) -> Result<Value, String> {
    let link = reached(state, &owner, &parameters.template, parameters.index).await?;
    end_of(&link, &parameters).await
}

/// [`end`], of the puppet whose stream is `link`.
async fn end_of(link: &Link, parameters: &One) -> Result<Value, String> {
    let Some(run) = link.run().await else {
        return Err(format!("{} is in no run, so there is none to end", called(parameters)));
    };
    link.command(|id| Down::End { id, run }).await?;
    Ok(json!({ "ended": true }))
}

/// `start_autonomous_run`: a run of the calling agent's eager
/// puppet's own, begun. Rules 3 and 4. The answer is `started`, true,
/// once the puppet is in that run.
pub async fn start_autonomous(state: &Shared, owner: Owner, parameters: One) -> Result<Value, String> {
    let template = parameters.template.trim();
    let kept = state.store.one(&state.client, &owner, template, parameters.index).await?.ok_or_else(|| format!("this agent has no puppet {} of the template {template}: `list_puppets` lists the ones it has", parameters.index))?;
    // Rule 3, before the puppet is reached at all.
    eager(kept.mode, &parameters)?;
    let link = reached(state, &owner, &parameters.template, parameters.index).await?;
    start_of(&link, &parameters).await
}

/// Rule 3: only the eager puppet begins a run of its own.
fn eager(mode: Mode, parameters: &One) -> Result<(), String> {
    match mode {
        Mode::Eager => Ok(()),
        Mode::Lazy => Err(format!("{} is lazy, and only an eager puppet begins a run of its own: nothing was asked of it", called(parameters))),
    }
}

/// [`start_autonomous`], of the eager puppet whose stream is `link`.
async fn start_of(link: &Link, parameters: &One) -> Result<Value, String> {
    // Rule 3.
    if let Some(running) = link.running().await {
        return Err(format!("{} is in a run already, of the kind `{}`, and begins one of its own only from none: nothing was asked of it", called(parameters), running.kind()));
    }
    // Rule 4: no time limit.
    link.command(|id| Down::Autonomous { id }).await.map_err(|why| format!("{} began no run of its own: {why}", called(parameters)))?;
    Ok(json!({ "started": true }))
}

/// `kill_puppet`: the calling agent's puppet, killed. Rule 5. The
/// answer is `killed`, true, once the puppet has said it is dying.
pub async fn kill(state: &Shared, owner: Owner, parameters: Kill) -> Result<Value, String> {
    let link = reached(state, &owner, &parameters.template, parameters.index).await?;
    let named = One { template: parameters.template, index: parameters.index };
    kill_of(&link, &named, parameters.notification).await
}

/// [`kill`], of the puppet whose stream is `link`.
async fn kill_of(link: &Link, parameters: &One, notification: Option<Value>) -> Result<Value, String> {
    match link.command(|id| Down::Kill { id, notification }).await {
        Ok(_) => {
            // Rule 5: the puppet's program ends when its stream does.
            link.close().await;
            Ok(json!({ "killed": true }))
        }
        Err(why) if why == ENDED => Err(format!("the stream to {} ended before it answered, so whether it was killed is not known: `list_puppets` says whether it is running, and in a run", called(parameters))),
        Err(why) => Err(format!("{} was not killed: {why}", called(parameters))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_puppet_is_killed_when_it_says_so_and_its_stream_is_ended_then() {
        tokio::runtime::Builder::new_current_thread().enable_time().build().expect("a runtime").block_on(async {
            let (link, mut commands) = Link::new();
            link.heard(&json!({ "type": "hello", "mode": "eager", "run": null }).to_string()).await;
            let named = one();
            // The puppet refuses: it lives, and its stream stays.
            let puppet = async {
                let Some(Down::Kill { id, notification }) = commands.recv().await else { panic!("the command") };
                assert_eq!(notification, Some(json!("why")));
                link.heard(&json!({ "type": "answer", "id": id, "error": "the puppet is in no run" }).to_string()).await;
            };
            let (killed, ()) = tokio::join!(kill_of(&link, &named, Some(json!("why"))), puppet);
            assert!(killed.is_err_and(|why| why.contains("was not killed: the puppet is in no run")));
            assert!(tokio::time::timeout(std::time::Duration::ZERO, link.closed()).await.is_err());
            // The puppet says it is dying: its stream is ended, and nothing more is asked on it.
            let puppet = async {
                let Some(Down::Kill { id, notification: None }) = commands.recv().await else { panic!("the command") };
                link.heard(&json!({ "type": "answer", "id": id, "ok": null }).to_string()).await;
            };
            let (killed, ()) = tokio::join!(kill_of(&link, &named, None), puppet);
            assert_eq!(killed, Ok(json!({ "killed": true })));
            assert!(tokio::time::timeout(std::time::Duration::ZERO, link.closed()).await.is_ok());
            assert!(kill_of(&link, &named, None).await.is_err_and(|why| why.contains("whether it was killed is not known")));
        });
    }

    fn one() -> One {
        serde_json::from_value(json!({ "template": "t", "index": 0 })).expect("a puppet")
    }

    #[test]
    fn a_run_is_ended_and_one_of_its_own_begun_only_from_none() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let (link, mut commands) = Link::new();
            link.heard(&json!({ "type": "hello", "mode": "eager", "run": null }).to_string()).await;
            let named = one();
            // In no run, there is none to end.
            assert!(end_of(&link, &one()).await.is_err_and(|why| why.contains("is in no run")));
            // A lazy puppet is asked nothing.
            assert!(eager(Mode::Lazy, &one()).is_err_and(|why| why.contains("is lazy")));
            assert_eq!(eager(Mode::Eager, &one()), Ok(()));
            assert!(commands.try_recv().is_err());
            // From no run: the puppet is asked, and the answer waits for the run.
            let puppet = async {
                let Some(Down::Autonomous { id }) = commands.recv().await else { panic!("the command") };
                link.heard(&json!({ "type": "run", "id": "a", "request": { "type": "autonomous" } }).to_string()).await;
                link.heard(&json!({ "type": "answer", "id": id, "ok": { "run": "a" } }).to_string()).await;
            };
            let (started, ()) = tokio::join!(start_of(&link, &named), puppet);
            assert_eq!(started, Ok(json!({ "started": true })));
            // In that run, another is not asked for.
            assert!(start_of(&link, &one()).await.is_err_and(|why| why.contains("of the kind `autonomous`")));
            assert!(commands.try_recv().is_err());
            // The run is ended.
            let puppet = async {
                let Some(Down::End { id, run }) = commands.recv().await else { panic!("the command") };
                assert_eq!(run, "a");
                link.heard(&json!({ "type": "ended", "run": "a", "cause": "end" }).to_string()).await;
                link.heard(&json!({ "type": "answer", "id": id, "ok": null }).to_string()).await;
            };
            let (ended, ()) = tokio::join!(end_of(&link, &named), puppet);
            assert_eq!(ended, Ok(json!({ "ended": true })));
            assert_eq!(link.run().await, None);
            // Another run began first: the puppet says so, and it is this tool's error.
            let puppet = async {
                let Some(Down::Autonomous { id }) = commands.recv().await else { panic!("the command") };
                link.heard(&json!({ "type": "run", "id": "c", "request": { "type": "chat", "messages": [] } }).to_string()).await;
                link.heard(&json!({ "type": "answer", "id": id, "error": "a chat run began before the run of the puppet's own did" }).to_string()).await;
            };
            let (started, ()) = tokio::join!(start_of(&link, &named), puppet);
            assert!(started.is_err_and(|why| why.contains("began no run of its own: a chat run began")));
        });
    }
}
