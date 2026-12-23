//! The notices: an agent told that its puppets' queues hold
//! something, and `mute` and `unmute`, which hold the notices back.
//!
//! What a puppet is handed is kept in its queue: see
//! [`queue`](crate::queue). The agent the puppet is of is told of it
//! by a message, as any agent is sent one, exactly this and nothing
//! else, with one line for each of its puppets that has something new:
//!
//! ```text
//! <Puppeteer>
//! Puppet {template}.{index} has {n} messages in its queue
//! </Puppeteer>
//! ```
//!
//! The rules:
//!
//! 1. **An agent is sent at most one notice every [`EVERY`] seconds.**
//!    The first thing to come when none was sent in that time is told
//!    at once. Whatever comes before the time is up is told in one
//!    notice, when it is up.
//! 2. **Everything that comes is told of**, in the notice after it
//!    came. A notice counts a puppet only where something came to its
//!    queue since the last notice, and counts everything that queue
//!    holds then, what was told of before and is not read yet with it.
//!    What was read before the notice went is told of by none.
//! 3. **A muted agent is sent none** until the mute ends or it is
//!    muted no longer. What came meanwhile is told then, in one
//!    notice. A mute holds nothing back from a queue, and nothing
//!    from being read.
//! 4. **A mute lasts at most [`LONGEST`] seconds**, from when it is
//!    asked for. One asked for during a mute takes its place: the mute
//!    ends when the newer says.
//! 5. **A notice that could not be asked of the civilization, or that the
//!    civilization failed to deliver, is sent again**, no sooner than rule 1
//!    lets. One the civilization refuses, because the agent takes no message
//!    or this tool may send it none, is sent no more: the next thing
//!    to come is told as rule 2 says.
//! 6. **The clock runs while the tool does, and no longer.** The
//!    tool's image is a lazy one, stopped while nothing holds it: it
//!    is held while an agent that has it is in a run, a puppet
//!    among them, and while a puppet's stream is open. Nothing of the
//!    clock is kept in memory alone: what each agent was told, when,
//!    and until when it is muted are in the database, and the clock
//!    reads them at every start, once the tool is registered. So a
//!    notice that falls due while the tool is down is sent when it is
//!    next up, and not before.

use std::time::Duration;

use diverge_sdk::civilization::endpoints::agents::message::client::execute::execute;
use diverge_sdk::civilization::endpoints::agents::message::client::request::{Frame, Message, Recipient};
use diverge_sdk::civilization::endpoints::agents::message::server::response::Frame as Fate;
use diverge_sdk::civilization::reference;
use rmcp::model::ContentBlock;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::puppets::Owner;
use crate::queue::{self, Notice};
use crate::register;
use crate::state::Shared;

/// The seconds between two notices to one agent, at least: rule 1.
pub const EVERY: f64 = 60.0;

/// The longest mute, in seconds: rule 4. 24 hours.
pub const LONGEST: u64 = 24 * 60 * 60;

/// How long the clock waits before it tries again, when the database
/// cannot be reached.
const RETRY: Duration = Duration::from_secs(5);

/// `mute`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mute {
    /// How long to hold the notices back, in seconds from now: from 1
    /// to 86400, which is 24 hours.
    pub seconds: u64,
}

/// `unmute`'s parameters: none.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unmute {}

/// The notice, word for word: one line for each puppet, by its
/// template and its index, with how many items its queue holds.
pub fn text(puppets: &[(String, u64, u64)]) -> String {
    let mut text = String::from("<Puppeteer>\n");
    for (template, index, queued) in puppets {
        text.push_str(&format!("Puppet {template}.{index} has {queued} {} in its queue\n", if *queued == 1 { "message" } else { "messages" }));
    }
    text.push_str("</Puppeteer>");
    text
}

/// Run the clock, from the registration for the container's life:
/// rules 1, 3 and 6. Each
/// round sends every notice that is due, and then sleeps until the
/// next is, or until something comes into a queue or an agent's mute
/// changes, whichever is first; with none due, until that alone.
pub async fn run(state: Shared) {
    // Nothing of the proxy's is reached before the registration.
    register::registered().await;
    loop {
        match round(&state).await {
            Ok(Some(wait)) => {
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    () = state.wake.notified() => {}
                }
            }
            Ok(None) => state.wake.notified().await,
            Err(_) => tokio::time::sleep(RETRY).await,
        }
    }
}

/// One round: every notice due by now, sent; and how long until the
/// soonest of the rest is due.
async fn round(state: &Shared) -> Result<Option<Duration>, String> {
    let pool = state.store.pool(&state.client).await?;
    let mut soonest: Option<f64> = None;
    for (owner, wait) in queue::due(pool, EVERY).await? {
        if wait > 0.0 {
            soonest = Some(soonest.map_or(wait, |soonest| soonest.min(wait)));
        } else if let Some(notice) = queue::notice(pool, &owner, EVERY).await? {
            send(state.clone(), owner, notice);
        }
    }
    Ok(soonest.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok()))
}

/// Whether a notice with this fate is sent again: rule 5.
fn again(fate: &Result<Fate, String>) -> bool {
    matches!(fate, Err(_) | Ok(Fate::Error(_)))
}

/// Send `owner` the notice `notice`, on a task of its own: the
/// civilization's answer comes only when the agent's program has the
/// message, which may be a whole start away, and no other agent's
/// notice waits for it. Rule 5.
fn send(state: Shared, owner: Owner, notice: Notice) {
    tokio::spawn(async move {
        let request = &Frame { agent: Recipient::Here(reference::Agent::TemplateIndex { template: owner.template.clone(), index: owner.index }), message: Message::Chat { content: vec![ContentBlock::text(text(&notice.puppets))] }, watch: None, relay: None, account: None };
        let fate = state.civilization.open(&state.client, "the notice", |handle| async move { execute(&handle, request).await }).await;
        if again(&fate) {
            if let Ok(pool) = state.store.pool(&state.client).await {
                let _ = queue::untell(pool, &owner, &notice).await;
            }
            state.wake.notify_one();
        }
    });
}

/// `mute`: the calling agent is sent no notice for `seconds` from
/// now. Rules 3 and 4. The answer is `muted`, true, and `until`, when
/// the mute ends, in seconds since 1970.
pub async fn mute(state: &Shared, owner: Owner, parameters: Mute) -> Result<Value, String> {
    if !(1..=LONGEST).contains(&parameters.seconds) {
        return Err(format!("`seconds` is from 1 to {LONGEST}, which is 24 hours: nothing was muted"));
    }
    let until = queue::mute(state.store.pool(&state.client).await?, &owner, parameters.seconds).await?;
    state.wake.notify_one();
    Ok(json!({ "muted": true, "until": until }))
}

/// `unmute`: the calling agent is muted no longer, and what came
/// meanwhile is told as rule 1 lets. One that was not muted is left
/// as it was. The answer is `muted`, false.
pub async fn unmute(state: &Shared, owner: Owner, Unmute {}: Unmute) -> Result<Value, String> {
    queue::unmute(state.store.pool(&state.client).await?, &owner).await?;
    state.wake.notify_one();
    Ok(json!({ "muted": false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_is_a_line_for_each_puppet_between_the_tags() {
        assert_eq!(text(&[("ab12".to_string(), 0, 3)]), "<Puppeteer>\nPuppet ab12.0 has 3 messages in its queue\n</Puppeteer>");
        assert_eq!(text(&[("ab12".to_string(), 0, 1), ("cd34".to_string(), 7, 12)]), "<Puppeteer>\nPuppet ab12.0 has 1 message in its queue\nPuppet cd34.7 has 12 messages in its queue\n</Puppeteer>");
    }

    #[test]
    fn a_notice_is_sent_again_only_where_it_was_not_delivered_and_not_refused() {
        assert!(again(&Err("the civilization could not be reached".to_string())));
        assert!(!again(&Ok(Fate::Delivered)));
        assert!(!again(&Ok(Fate::Forbidden)));
        assert!(!again(&Ok(Fate::NoChat)));
    }

    #[test]
    fn a_mute_is_seconds_and_no_more_than_a_day() {
        assert_eq!(LONGEST, 86_400);
        assert!(serde_json::from_value::<Mute>(json!({ "seconds": 3600 })).is_ok());
        assert!(serde_json::from_value::<Mute>(json!({})).is_err());
        assert!(serde_json::from_value::<Mute>(json!({ "seconds": -1 })).is_err());
        assert!(serde_json::from_value::<Mute>(json!({ "seconds": 60, "minutes": 1 })).is_err());
        assert!(serde_json::from_value::<Unmute>(json!({})).is_ok());
        assert!(serde_json::from_value::<Unmute>(json!({ "seconds": 1 })).is_err());
    }
}
