//! `create_puppet`, `list_puppets`, `get_puppet_arguments` and
//! `delete_puppet`: a puppet of the calling agent's own.
//!
//! The rules:
//!
//! 1. **Only an agent calls these.** A puppet is the agent's that
//!    made it, and there is no agent where a person or a tool calls.
//! 2. **An agent has only its own.** It lists the puppets it made,
//!    and reads and deletes those, and no other agent's are named to
//!    it or reached by it: see [`puppets`](crate::puppets).
//! 3. **A puppet is known as the daemon knows it**: by its `template`,
//!    an id, and its `index` among the agents of that template. Two
//!    puppets made with the same mode, dependencies and extras are of
//!    one template.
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
use crate::puppets::{Owner, Puppet, word};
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
    /// List only the puppets of this template, by its id. Absent,
    /// those of every template.
    #[serde(default)]
    pub template: Option<String>,
    /// List only the puppets after this `index`. The last `index` of
    /// one answer, to have the next page. Only with `template`.
    #[serde(default)]
    pub after: Option<u64>,
    /// List only the puppets before this `index`. Alone, it asks for
    /// the page that ends just before it. Only with `template`.
    #[serde(default)]
    pub before: Option<u64>,
    /// How many to answer at most. Absent, 50.
    #[serde(default)]
    pub count: Option<u64>,
}

/// One puppet, named: the parameters of `get_puppet_arguments` and of
/// `delete_puppet`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct One {
    /// The puppet's template, by its id, as `create_puppet` answered
    /// it and `list_puppets` gives it.
    pub template: String,
    /// The puppet's number among the agents of that template.
    pub index: u64,
}

/// The name a puppet is made under on the daemon, where no two agents
/// have one name: its mode, and sixteen characters no other has. No
/// caller sees it.
fn agent_name(mode: Mode) -> String {
    let chance = || std::collections::hash_map::RandomState::new().build_hasher().finish() as u32;
    format!("puppet-{}-{:08x}{:08x}", word(mode), chance(), chance())
}

/// The dependencies asked for, read: each is a dependency template,
/// or the whole is refused, with which one is not.
fn dependencies(asked: Vec<Value>) -> Result<Vec<Template>, String> {
    asked.into_iter().enumerate().map(|(place, dependency)| serde_json::from_value(dependency).map_err(|error| format!("`dependencies[{place}]` is not a dependency template: {error}"))).collect()
}

/// A puppet, as `list_puppets` states it, with what the daemon says
/// of it now where it said, and the kind of run the puppet says it is
/// in, where it is in one. Of its arguments only `dependencies` is
/// here, the tools it depends on beside this one, each as it was
/// given: the whole is `get_puppet_arguments`'.
fn stated(puppet: &Puppet, found: Option<puppet::Found>, run: Option<&str>, queued: u64) -> Value {
    let mut stated = json!({
        "template": puppet.template,
        "index": puppet.index,
        "mode": word(puppet.mode),
        "memory": puppet::MEMORY.saturating_add(puppet.extra_memory),
        "disk": puppet::DISK.saturating_add(puppet.extra_disk),
        "dependencies": puppet.arguments.get("dependencies").cloned().unwrap_or_else(|| json!([])),
        "created": puppet.created,
        "queued": queued,
    });
    if let Some(found) = found {
        stated["running"] = json!(found.running);
        stated["in_run"] = json!(found.in_run);
    }
    if let Some(kind) = run {
        stated["run"] = json!(kind);
    }
    stated
}

/// Delete what is left of every creation that died with its
/// container: a puppet kept with no number for longer than a creation
/// takes. One the daemon no longer has, or never had, is forgotten;
/// one that cannot be deleted yet is left for the next time. Nothing
/// here fails the call it is made in.
async fn sweep(state: &Shared) {
    for left in state.store.abandoned(&state.client).await.unwrap_or_default() {
        if matches!(puppet::delete(state, puppet::named(&left.agent_name, None)).await, Ok(puppet::Deleted::Gone)) {
            let _ = state.store.forget(&state.client, &left.agent_name).await;
        }
    }
}

/// `create_puppet`: a puppet, made for the agent that asked.
///
/// The rules:
///
/// 1. The template is the puppet's image, of the mode asked for, with
///    the memory and the disk asked for beyond its own, this tool as
///    the one it belongs to, and the tools it depends on beside. One
///    the same is used again, and one that was deleted is made again.
/// 2. The puppet is kept before the daemon is asked to make it, so
///    that one half made is not lost: see
///    [`puppets`](crate::puppets).
/// 3. It is made from the template, and tagged as this tool's.
/// 4. A failure at any step is this tool's error, and no puppet is
///    made: what was made of one is deleted, now or when it can be.
/// 5. The answer is `template` and `index`, which name the puppet;
///    `mode`; and `memory` and `disk`, what it has in all, in bytes.
pub async fn create(state: &Shared, owner: Owner, parameters: Create) -> Result<Value, String> {
    let mode = parameters.mode;
    if !puppet::released(mode) {
        return Err(format!("this Puppeteer tool was built before the {} puppet's image was released, and has no image to make one of: a later release of it does", word(mode)));
    }
    let (own, tag) = (register::own()?, register::tag()?);
    let depended = dependencies(parameters.dependencies)?;
    let (extra_memory, extra_disk) = (parameters.extra_memory.unwrap_or(0), parameters.extra_disk.unwrap_or(0));
    sweep(state).await;
    // Rule 1.
    let made = puppet::template(mode, extra_memory, extra_disk, own, depended);
    let arguments = made.arguments.clone();
    let template = puppet::make_template(state, made).await.map_err(|why| format!("no puppet was made: {why}"))?;
    // Rule 2.
    let kept = Puppet { agent_name: agent_name(mode), mode, template: template.clone(), index: None, extra_memory, extra_disk, arguments, created: 0 };
    state.store.begin(&state.client, &owner, &kept).await?;
    // Rule 3.
    match puppet::make(state, &template, &kept.agent_name, &tag).await {
        Ok(index) => {
            state.store.created(&state.client, &kept.agent_name, index).await?;
            // Rule 5.
            Ok(json!({ "template": template, "index": index, "mode": word(mode), "memory": puppet::MEMORY.saturating_add(extra_memory), "disk": puppet::DISK.saturating_add(extra_disk) }))
        }
        // Rule 4.
        Err(unmade) => {
            if !unmade.left || matches!(puppet::delete(state, puppet::named(&kept.agent_name, None)).await, Ok(puppet::Deleted::Gone)) {
                let _ = state.store.forget(&state.client, &kept.agent_name).await;
            }
            Err(format!("no puppet was made: {}", unmade.why))
        }
    }
}

/// `list_puppets`: the puppets the calling agent made, as `puppets`,
/// by `template` and by `index` in each, with `more_before` and
/// `more_after`. Each has what is kept of it, with its dependencies and
/// not the rest of its arguments, and
/// `running` and `in_run`, what the daemon says of it at this moment,
/// where it said, and `queued`, how many things it was handed are in
/// its queue.
///
/// `after` and `before` are indices, and an index is one template's:
/// they are taken only with `template`.
pub async fn list(state: &Shared, owner: Owner, parameters: List) -> Result<Value, String> {
    if parameters.template.is_none() && (parameters.after.is_some() || parameters.before.is_some()) {
        return Err("`after` and `before` are indices, and an index is one template's: state `template` with them".to_string());
    }
    sweep(state).await;
    let puppets = state.store.of(&state.client, &owner, parameters.template.as_deref()).await?;
    let (after, before) = (parameters.after.map(|index| index.to_string()), parameters.before.map(|index| index.to_string()));
    let asked = Asked { after: after.as_deref(), before: before.as_deref(), count: parameters.count };
    let (page, more_before, more_after) = page::cut(puppets, asked, |sorted, cursor| {
        let index: u64 = cursor.parse().map_err(|_| "an index is a number".to_string())?;
        Ok((sorted.partition_point(|puppet| puppet.index < Some(index)), sorted.partition_point(|puppet| puppet.index <= Some(index))))
    })?;
    // How many things each was handed are in its queue.
    let queued = crate::queue::queued(state.store.pool(&state.client).await?, &owner).await?;
    let mut stating = Vec::with_capacity(page.len());
    for kept in &page {
        // What the daemon says is beside what is kept, and a puppet is
        // listed without it where the daemon did not say.
        let found = match kept.index {
            Some(index) => puppet::get(state, puppet::named(&kept.agent_name, Some((&kept.template, index)))).await.ok().flatten(),
            None => None,
        };
        // What kind of run it is in, the puppet itself says, over its
        // stream.
        let run = kept.index.and_then(|index| state.links.of(&(kept.template.clone(), index))).and_then(|link| link.running());
        let queued = kept.index.and_then(|index| queued.get(&(kept.template.clone(), index))).copied().unwrap_or(0);
        stating.push(stated(kept, found, run.as_ref().map(|running| running.kind()), queued));
    }
    Ok(page::answered("puppets", stating, more_before, more_after))
}

/// The calling agent's puppet `one`, or that it has none such.
async fn kept(state: &Shared, owner: &Owner, one: &One) -> Result<Puppet, String> {
    let template = one.template.trim();
    state.store.one(&state.client, owner, template, one.index).await?.ok_or_else(|| format!("this agent has no puppet {} of the template {template}: `list_puppets` lists the ones it has", one.index))
}

/// `get_puppet_arguments`: the arguments the calling agent's puppet
/// was made with, as `arguments`: `puppeteer`, this tool as the
/// puppet declares it, and `dependencies`, the tools it depends on
/// beside. They are its template's, so every puppet of one template
/// has the same.
pub async fn arguments(state: &Shared, owner: Owner, parameters: One) -> Result<Value, String> {
    Ok(json!({ "arguments": kept(state, &owner, &parameters).await?.arguments }))
}

/// `delete_puppet`: the calling agent's puppet, deleted from the
/// daemon.
///
/// The rules:
///
/// 1. A puppet in a run is not deleted, and nothing is done: that is
///    this tool's error. It is deleted once the run has ended.
/// 2. Otherwise it is deleted, an eager one as a lazy one. One the
///    daemon no longer has is deleted already.
/// 3. The answer is `deleted`, true.
pub async fn delete(state: &Shared, owner: Owner, parameters: One) -> Result<Value, String> {
    let kept = kept(state, &owner, &parameters).await?;
    match puppet::delete(state, puppet::named(&kept.agent_name, Some((&kept.template, parameters.index)))).await? {
        // Rule 1.
        puppet::Deleted::Active => Err(format!("the puppet {} of the template {} is in a run, and a puppet is deleted only while it is in none: nothing was done. It can be deleted once its run has ended", parameters.index, kept.template)),
        // Rules 2 and 3.
        puppet::Deleted::Gone => {
            state.store.forget(&state.client, &kept.agent_name).await?;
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
        assert!(serde_json::from_value::<List>(json!({ "template": "ab", "after": 3 })).is_ok());
        // A puppet is named by both, and by nothing else.
        assert!(serde_json::from_value::<One>(json!({ "template": "ab", "index": 0 })).is_ok());
        assert!(serde_json::from_value::<One>(json!({ "index": 0 })).is_err());
        assert!(serde_json::from_value::<One>(json!({ "template": "ab" })).is_err());
    }

    #[test]
    fn a_puppet_is_made_under_a_name_no_other_has() {
        let (one, other) = (agent_name(Mode::Lazy), agent_name(Mode::Lazy));
        assert!(one.starts_with("puppet-lazy-") && one.len() == "puppet-lazy-".len() + 16, "{one}");
        assert_ne!(one, other);
    }

    #[test]
    fn a_dependency_is_a_template_or_the_whole_is_refused() {
        let template = json!({ "image": { "digest": "sha256:aa" }, "extra_memory": 0, "extra_disk": 0, "arguments": {} });
        assert_eq!(dependencies(vec![template.clone()]).expect("one").len(), 1);
        assert!(dependencies(vec![template, json!({ "image": "sha256:bb" })]).is_err_and(|why| why.starts_with("`dependencies[1]`")));
    }

    #[test]
    fn a_puppet_is_listed_with_its_dependencies_and_not_this_tool() {
        let kept = Puppet { agent_name: "puppet-eager-0".to_string(), mode: Mode::Eager, template: "t".to_string(), index: Some(2), extra_memory: 1024, extra_disk: 0, arguments: json!({ "puppeteer": { "image": { "digest": "sha256:aa" } }, "dependencies": [{ "image": { "digest": "sha256:bb" } }] }), created: 7 };
        assert_eq!(stated(&kept, None, None, 0), json!({ "template": "t", "index": 2, "mode": "eager", "memory": puppet::MEMORY + 1024, "disk": puppet::DISK, "dependencies": [{ "image": { "digest": "sha256:bb" } }], "created": 7, "queued": 0 }));
        let told = stated(&kept, Some(puppet::Found { index: 2, running: true, in_run: true }), Some("chat"), 3);
        assert_eq!(told["queued"], 3);
        assert_eq!((told["running"].clone(), told["in_run"].clone(), told["run"].clone()), (json!(true), json!(true), json!("chat")));
    }
}
