//! `end_run` and `start_autonomous_run`: a run of a puppet of the
//! calling agent's own, ended, and one of the puppet's own begun.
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

use puppeteer_agent_library::Mode;
use puppeteer_agent_library::protocol::Down;
use serde_json::{Value, json};

use crate::commands::reached;
use crate::link::Link;
use crate::puppets::Owner;
use crate::state::Shared;
use crate::tools::One;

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
    let Some(run) = link.run() else {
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
    if let Some(running) = link.running() {
        return Err(format!("{} is in a run already, of the kind `{}`, and begins one of its own only from none: nothing was asked of it", called(parameters), running.kind()));
    }
    // Rule 4: no time limit.
    link.command(|id| Down::Autonomous { id }).await.map_err(|why| format!("{} began no run of its own: {why}", called(parameters)))?;
    Ok(json!({ "started": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> One {
        serde_json::from_value(json!({ "template": "t", "index": 0 })).expect("a puppet")
    }

    #[test]
    fn a_run_is_ended_and_one_of_its_own_begun_only_from_none() {
        tokio::runtime::Builder::new_current_thread().build().expect("a runtime").block_on(async {
            let (link, mut commands) = Link::new();
            link.heard(&json!({ "type": "hello", "mode": "eager", "run": null }).to_string());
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
                link.heard(&json!({ "type": "run", "id": "a", "request": { "type": "autonomous" } }).to_string());
                link.heard(&json!({ "type": "answer", "id": id, "ok": { "run": "a" } }).to_string());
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
                link.heard(&json!({ "type": "ended", "run": "a", "cause": "end" }).to_string());
                link.heard(&json!({ "type": "answer", "id": id, "ok": null }).to_string());
            };
            let (ended, ()) = tokio::join!(end_of(&link, &named), puppet);
            assert_eq!(ended, Ok(json!({ "ended": true })));
            assert_eq!(link.run(), None);
            // Another run began first: the puppet says so, and it is this tool's error.
            let puppet = async {
                let Some(Down::Autonomous { id }) = commands.recv().await else { panic!("the command") };
                link.heard(&json!({ "type": "run", "id": "c", "request": { "type": "chat", "messages": [] } }).to_string());
                link.heard(&json!({ "type": "answer", "id": id, "error": "a chat run began before the run of the puppet's own did" }).to_string());
            };
            let (started, ()) = tokio::join!(start_of(&link, &named), puppet);
            assert!(started.is_err_and(|why| why.contains("began no run of its own: a chat run began")));
        });
    }
}
