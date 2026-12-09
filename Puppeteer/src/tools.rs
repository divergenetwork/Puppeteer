//! `create_puppet`, `list_puppets` and `delete_puppet`: a puppet of
//! the calling agent's own.
//!
//! The rules:
//!
//! 1. **Only an agent calls these.** A puppet is the agent's that
//!    made it, and there is no agent where a person or a tool calls.
//! 2. **An agent has only its own.** It lists the puppets it made,
//!    and deletes those, and no other agent's are named to it or
//!    reached by it: see [`puppets`](crate::puppets).
//! 3. **A puppet is known by its mode and its index**, and has no
//!    name: the index is given when it is made.
//! 4. **A puppet is deleted only while it is in no run.** The daemon
//!    deletes no agent that is in one, and this tool ends none to
//!    delete it. An eager puppet is deleted as a lazy one is: the
//!    daemon keeps it running no longer, and stops it.

use std::hash::{BuildHasher as _, Hasher as _};

use diverge_sdk::shared::containers::dependencies::Template;
use puppeteer_agent_library::Mode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::page::{self, Asked};
use crate::puppets::{CREATING, Owner, Puppet, Which, word};
use crate::state::Shared;
use crate::{puppet, register};

/// `create_puppet`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Create {
    /// How the puppet is kept running: `eager`, always, or `lazy`,
    /// only while something holds it.
    pub mode: Mode,
    /// The tools the puppet depends on, beside this one: each a
    /// dependency template, `{"image":{"digest":"sha256:…","references":[{"registry":"…","name":"…"}]},"extra_memory":0,"extra_disk":0,"arguments":{…}}`.
    /// Absent, none.
    #[serde(default)]
    pub dependencies: Vec<Value>,
    /// Memory beyond the puppet's own 128 MiB, in bytes. Absent, 0.
    #[serde(default)]
    pub extra_memory: Option<u64>,
    /// Disk beyond the puppet's own 256 MiB, in bytes. Absent, 0.
    #[serde(default)]
    pub extra_disk: Option<u64>,
}

/// `list_puppets`' parameters.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// List only the puppets of this mode, `eager` or `lazy`. Absent,
    /// both: the eager ones first.
    #[serde(default)]
    pub mode: Option<Mode>,
    /// List only the puppets after this `index`. The last `index` of
    /// one answer, to have the next page. Only with `mode`.
    #[serde(default)]
    pub after: Option<u64>,
    /// List only the puppets before this `index`. Alone, it asks for
    /// the page that ends just before it. Only with `mode`.
    #[serde(default)]
    pub before: Option<u64>,
    /// How many to answer at most. Absent, 50.
    #[serde(default)]
    pub count: Option<u64>,
}

/// `delete_puppet`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    /// The puppet's mode, `eager` or `lazy`.
    pub mode: Mode,
    /// The puppet's index among the calling agent's puppets of that
    /// mode, as `create_puppet` answered it and `list_puppets` gives
    /// it.
    pub index: u64,
}

/// The name a puppet has on the daemon, where no two agents have one
/// name: its mode, its index, and eight characters no other has. No
/// caller sees it.
fn agent_name(mode: Mode, number: u64) -> String {
    let chance = std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("puppet-{}-{number}-{:08x}", word(mode), chance as u32)
}

/// The dependencies asked for, read: each is a dependency template,
/// or the whole is refused, with which one is not.
fn dependencies(asked: Vec<Value>) -> Result<Vec<Template>, String> {
    asked.into_iter().enumerate().map(|(place, dependency)| serde_json::from_value(dependency).map_err(|error| format!("`dependencies[{place}]` is not a dependency template: {error}"))).collect()
}

/// Where the daemon has a puppet: its template there and its number
/// among the agents of that template, as the daemon names any agent.
fn agent(template: &str, index: u64) -> Value {
    json!({ "template": template, "index": index })
}

/// A puppet, as `list_puppets` states it, with what the daemon says
/// of it now where it said.
fn stated(puppet: &Puppet, found: Option<puppet::Found>) -> Value {
    let mut stated = json!({
        "mode": word(puppet.mode),
        "index": puppet.number,
        "agent": puppet.placed().map(|(template, index)| agent(template, index)),
        "memory": puppet::MEMORY.saturating_add(puppet.extra_memory),
        "disk": puppet::DISK.saturating_add(puppet.extra_disk),
        "dependencies": puppet.dependencies,
        "created": puppet.created,
        "status": puppet.status,
    });
    if let Some(found) = found {
        stated["running"] = json!(found.running);
        stated["in_run"] = json!(found.in_run);
    }
    stated
}

/// `create_puppet`: a puppet, made for the agent that asked.
///
/// The rules:
///
/// 1. It is given its index and kept before the daemon is asked for
///    anything, so that one half made is still listed, and can be
///    deleted.
/// 2. The template is the puppet's image, of the mode asked for, with
///    the memory and the disk asked for beyond its own, this tool as
///    the one it belongs to, and the tools it depends on beside. One
///    the same is used again, and one that was deleted is made again.
/// 3. The puppet is made from it, and tagged as this tool's.
/// 4. A failure at any step is this tool's error. What was made is
///    deleted where it can be, and the puppet forgotten; its index is
///    not used again.
/// 5. The answer is `mode` and `index`, which name the puppet to this
///    tool; `agent`, its `template` and `index` on the daemon; and
///    `memory` and `disk`, what it has in all, in bytes.
pub async fn create(state: &Shared, owner: Owner, parameters: Create) -> Result<Value, String> {
    let mode = parameters.mode;
    if !puppet::released(mode) {
        return Err(format!("this Puppeteer tool was built before the {} puppet's image was released, and has no image to make one of: a later release of it does", word(mode)));
    }
    let (own, tag) = (register::own()?, register::tag()?);
    let depended = dependencies(parameters.dependencies)?;
    let (extra_memory, extra_disk) = (parameters.extra_memory.unwrap_or(0), parameters.extra_disk.unwrap_or(0));
    // Rule 1.
    let kept = Puppet { mode, number: 0, agent_name: String::new(), template: None, index: None, extra_memory, extra_disk, dependencies: depended.iter().map(|dependency| dependency.image.digest.clone()).collect(), status: CREATING.to_string(), created: 0 };
    let (number, agent_name) = state.store.begin(&state.client, &owner, &kept, |number| agent_name(mode, number)).await?;
    let which = Which { owner: &owner, mode, number };
    let called = format!("the {} puppet {number}", word(mode));
    // Rule 2.
    let template = match puppet::make_template(state, puppet::template(mode, extra_memory, extra_disk, own, depended)).await {
        Ok(template) => template,
        // Rule 4: nothing was made.
        Err(why) => {
            let _ = state.store.forget(&state.client, which).await;
            return Err(format!("no puppet was made: {why}"));
        }
    };
    // Rule 3.
    match puppet::make(state, &template, &agent_name, &tag).await {
        Ok(index) => {
            state.store.created(&state.client, which, &template, index).await?;
            // Rule 5.
            Ok(json!({ "mode": word(mode), "index": number, "agent": agent(&template, index), "memory": puppet::MEMORY.saturating_add(extra_memory), "disk": puppet::DISK.saturating_add(extra_disk) }))
        }
        // Rule 4.
        Err(unmade) => {
            let gone = !unmade.left || matches!(puppet::delete(state, puppet::named(&agent_name, None)).await, Ok(puppet::Deleted::Gone));
            if gone {
                let _ = state.store.forget(&state.client, which).await;
                return Err(format!("no puppet was made: {}", unmade.why));
            }
            Err(format!("{called} was not made whole: {}. What was made of it could not be deleted, so it is listed as `creating`: `delete_puppet` tries again", unmade.why))
        }
    }
}

/// `list_puppets`: the puppets the calling agent made, as `puppets`,
/// the eager ones first and each mode's by `index`, with `more_before`
/// and `more_after`. Each has what is kept of it, and `running` and
/// `in_run`, what the daemon says of it at this moment, where it said.
///
/// `after` and `before` are indices, and an index is one mode's: they
/// are taken only with `mode`.
pub async fn list(state: &Shared, owner: Owner, parameters: List) -> Result<Value, String> {
    if parameters.mode.is_none() && (parameters.after.is_some() || parameters.before.is_some()) {
        return Err("`after` and `before` are indices, and an index is one mode's: state `mode` with them".to_string());
    }
    let puppets = state.store.of(&state.client, &owner, parameters.mode).await?;
    let (after, before) = (parameters.after.map(|index| index.to_string()), parameters.before.map(|index| index.to_string()));
    let asked = Asked { after: after.as_deref(), before: before.as_deref(), count: parameters.count };
    let (page, more_before, more_after) = page::cut(puppets, asked, |sorted, cursor| {
        let index: u64 = cursor.parse().map_err(|_| "an index is a number".to_string())?;
        Ok((sorted.partition_point(|puppet| puppet.number < index), sorted.partition_point(|puppet| puppet.number <= index)))
    })?;
    let mut stating = Vec::with_capacity(page.len());
    for kept in &page {
        // What the daemon says is beside what is kept, and a puppet is
        // listed without it where the daemon did not say.
        let found = match kept.placed() {
            Some(placed) => puppet::get(state, puppet::named(&kept.agent_name, Some(placed))).await.ok().flatten(),
            None => None,
        };
        stating.push(stated(kept, found));
    }
    Ok(page::answered("puppets", stating, more_before, more_after))
}

/// `delete_puppet`: the calling agent's puppet of that `mode` and
/// `index`, deleted from the daemon.
///
/// The rules:
///
/// 1. A puppet in a run is not deleted, and nothing is done: that is
///    this tool's error. It is deleted once the run has ended.
/// 2. Otherwise it is deleted, an eager one as a lazy one. One the
///    daemon no longer has is deleted already.
/// 3. The answer is `deleted`, true.
pub async fn delete(state: &Shared, owner: Owner, parameters: Delete) -> Result<Value, String> {
    let (mode, number) = (parameters.mode, parameters.index);
    let which = Which { owner: &owner, mode, number };
    let called = format!("{} puppet {number}", word(mode));
    let kept = state.store.one(&state.client, which).await?.ok_or_else(|| format!("this agent has no {called}: `list_puppets` lists the ones it has"))?;
    match puppet::delete(state, puppet::named(&kept.agent_name, kept.placed())).await? {
        // Rule 1.
        puppet::Deleted::Active => Err(format!("the {called} is in a run, and a puppet is deleted only while it is in none: nothing was done. It can be deleted once its run has ended")),
        // Rules 2 and 3.
        puppet::Deleted::Gone => {
            state.store.forget(&state.client, which).await?;
            Ok(json!({ "deleted": true }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameters_are_read() {
        let create: Create = serde_json::from_value(json!({ "mode": "lazy" })).expect("a mode");
        assert_eq!((create.mode, create.dependencies.len(), create.extra_memory, create.extra_disk), (Mode::Lazy, 0, None, None));
        assert!(serde_json::from_value::<Create>(json!({ "mode": "eager", "dependencies": [{}], "extra_memory": 1024, "extra_disk": 0 })).is_ok());
        // The mode is stated, and is one of the two.
        assert!(serde_json::from_value::<Create>(json!({})).is_err());
        assert!(serde_json::from_value::<Create>(json!({ "mode": "keen" })).is_err());
        // A puppet takes no name, no volume, and nothing else.
        assert!(serde_json::from_value::<Create>(json!({ "mode": "lazy", "name": "main" })).is_err());
        assert!(serde_json::from_value::<Create>(json!({ "mode": "lazy", "volume_mounts": [] })).is_err());
        assert!(serde_json::from_value::<List>(json!({})).is_ok());
        assert!(serde_json::from_value::<List>(json!({ "mode": "eager", "after": 3 })).is_ok());
        assert!(serde_json::from_value::<Delete>(json!({ "mode": "lazy", "index": 0 })).is_ok());
        assert!(serde_json::from_value::<Delete>(json!({ "index": 0 })).is_err());
        assert!(serde_json::from_value::<Delete>(json!({ "mode": "lazy" })).is_err());
    }

    #[test]
    fn a_puppet_is_named_uniquely_on_the_daemon() {
        let (one, other) = (agent_name(Mode::Lazy, 3), agent_name(Mode::Lazy, 3));
        assert!(one.starts_with("puppet-lazy-3-") && one.len() == "puppet-lazy-3-".len() + 8, "{one}");
        assert_ne!(one, other);
    }

    #[test]
    fn a_dependency_is_a_template_or_the_whole_is_refused() {
        let template = json!({ "image": { "digest": "sha256:aa" }, "extra_memory": 0, "extra_disk": 0, "arguments": {} });
        assert_eq!(dependencies(vec![template.clone()]).expect("one").len(), 1);
        assert!(dependencies(vec![template, json!({ "image": "sha256:bb" })]).is_err_and(|why| why.starts_with("`dependencies[1]`")));
    }

    #[test]
    fn a_puppet_is_stated_with_what_it_has_in_all_and_what_the_daemon_says() {
        let mut kept = Puppet { mode: Mode::Eager, number: 4, agent_name: "puppet-eager-4-0".to_string(), template: Some("t".to_string()), index: Some(2), extra_memory: 1024, extra_disk: 0, dependencies: vec!["sha256:bb".to_string()], status: "created".to_string(), created: 7 };
        let plain = json!({ "mode": "eager", "index": 4, "agent": { "template": "t", "index": 2 }, "memory": puppet::MEMORY + 1024, "disk": puppet::DISK, "dependencies": ["sha256:bb"], "created": 7, "status": "created" });
        assert_eq!(stated(&kept, None), plain);
        let told = stated(&kept, Some(puppet::Found { index: 2, running: true, in_run: false }));
        assert_eq!((told["running"].clone(), told["in_run"].clone()), (json!(true), json!(false)));
        // One the daemon has not made is on the daemon nowhere.
        kept.index = None;
        assert_eq!(stated(&kept, None)["agent"], Value::Null);
    }
}
