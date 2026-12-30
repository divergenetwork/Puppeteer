//! `create_puppet`, `list_puppets`, `add_tool`, `remove_tool` and
//! `delete_puppet`: a puppet of the calling agent's own.
//!
//! The rules:
//!
//! 1. **Only an agent calls these.** A puppet is the agent's that
//!    made it, and there is no agent where a person or a tool calls.
//! 2. **An agent has only its own.** It lists the puppets it made,
//!    and reads and deletes those, and no other agent's are named to
//!    it or reached by it: see [`puppets`](crate::puppets).
//! 3. **A puppet is known as the civilization knows it**: by its `template`,
//!    an id, and its `index` among the agents of that template. Two
//!    puppets made with the same mode and extras are of one template,
//!    whatever tools each has.
//! 4. **A puppet's tools are attached to it**, each by its tool
//!    template's id, and are this tool's to attach and detach: at the
//!    puppet's making, and at any time after, in a run or out of one.
//!    Which it may give is this tool's own authorizer's to say.
//! 5. **A puppet is deleted only while it is in no run.** The civilization
//!    deletes no agent that is in one, and this tool ends none to
//!    delete it. An eager puppet is deleted as a lazy one is: the
//!    civilization keeps it running no longer, and stops it.
//! 6. **What a making that did not finish left is deleted** the next time
//!    a puppet is made or listed: see [`sweep`]. The names of those being
//!    made now are held in memory, so that none is taken for one of
//!    these, however long its making takes.

use std::collections::HashMap;
use std::hash::{BuildHasher as _, Hasher as _};

use puppeteer_agent_library::Mode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::link::Key;
use crate::page::{self, Asked};
use crate::puppets::{Owner, Puppet, word};
use crate::state::Shared;
use crate::fault::Fault;
use crate::puppet::{self, Why};

/// `create_puppet`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Create {
    /// How the puppet is kept running: `eager`, always, or `lazy`,
    /// only while something holds it.
    pub mode: Mode,
    /// The tools the puppet is given, beside this one: each a tool
    /// template that exists on the civilization, by its id, 64 hex digits.
    /// Absent, none.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Memory beyond the puppet's own 96 MiB, in bytes. Absent, 0.
    #[serde(default)]
    pub extra_memory: Option<u64>,
    /// Disk beyond the puppet's own 256 MiB, in bytes. Absent, 0.
    #[serde(default)]
    pub extra_disk: Option<u64>,
    /// Why you want this puppet: read by what authorizes it.
    pub justification: String,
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

/// `add_tool`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Give {
    /// The puppet's template, by its id.
    pub template: String,
    /// The puppet's index.
    pub index: u64,
    /// The tool template, by its id, 64 hex digits.
    pub tool: String,
    /// Why the puppet should have it: read by what authorizes it.
    pub justification: String,
}

/// `remove_tool`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tooling {
    /// The puppet's template, by its id.
    pub template: String,
    /// The puppet's index.
    pub index: u64,
    /// The tool template, by its id, 64 hex digits.
    pub tool: String,
}

/// `delete_puppet`'s parameters.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    /// The puppet's template, by its id.
    pub template: String,
    /// The puppet's index.
    pub index: u64,
    /// Why it should go: read by what authorizes it.
    pub justification: String,
}

/// One puppet, named: the parameters of `end_run` and of
/// `start_autonomous_run`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct One {
    /// The puppet's template, by its id.
    pub template: String,
    /// The puppet's index.
    pub index: u64,
}

/// The name a puppet is made under on the civilization, where no two agents
/// have one name: its mode, and sixteen characters no other has. No
/// caller sees it.
fn agent_name(mode: Mode) -> String {
    let chance = || std::collections::hash_map::RandomState::new().build_hasher().finish() as u32;
    format!("puppet-{}-{:08x}{:08x}", word(mode), chance(), chance())
}

/// A tool template's id, read: trimmed, and one that reads as an id,
/// or refused as what `what` names.
fn id(what: &str, asked: &str) -> Result<String, String> {
    let id = asked.trim();
    if puppet::is_id(id) { Ok(id.to_string()) } else { Err(format!("{what} is not a tool template's id: an id is 64 hex digits, lowercase, as the civilization gives one when a tool template is made")) }
}

/// The tools asked for, read: each a tool template's id, none twice,
/// or the whole is refused, with which one is not.
fn tools(asked: Vec<String>) -> Result<Vec<String>, String> {
    let mut read: Vec<String> = Vec::with_capacity(asked.len());
    for (place, tool) in asked.iter().enumerate() {
        let tool = id(&format!("`tools[{place}]`"), tool)?;
        if read.contains(&tool) {
            return Err(format!("`tools[{place}]` is listed twice: a puppet has a tool once"));
        }
        read.push(tool);
    }
    Ok(read)
}

/// A puppet, as `list_puppets` states it, with what the civilization says
/// of it now where it said: whether it is running and in a run, and
/// `tools`, the tool templates attached to it, by id. And the kind
/// of run the puppet says it is in, where it is in one.
fn stated(puppet: &Puppet, found: Option<puppet::Found>, run: Option<&str>, queued: u64) -> Value {
    let mut stated = json!({
        "template": puppet.template,
        "index": puppet.index,
        "mode": word(puppet.mode),
        "memory": puppet::MEMORY.saturating_add(puppet.extra_memory),
        "disk": puppet::DISK.saturating_add(puppet.extra_disk),
        "created": puppet.created,
        "queued": queued,
    });
    if let Some(found) = found {
        stated["running"] = json!(found.running);
        stated["in_run"] = json!(found.in_run);
        stated["tools"] = json!(found.tools);
    }
    if let Some(kind) = run {
        stated["run"] = json!(kind);
    }
    stated
}

/// Delete what is left of the puppet named `agent_name`, of `owner`, whose
/// making did not finish, and forget it. The caller has its name among the
/// [`spared`](crate::state::State::spared) already, and it stays there only
/// where the civilization would not have it deleted: that is not asked
/// again while this program runs. Anything else that keeps it is tried
/// again at the next [`sweep`].
async fn clean(state: &Shared, owner: &Owner, agent_name: &str) {
    let refused = match puppet::delete(state, owner, puppet::named(agent_name, None), Why::Unfinished).await {
        Ok(puppet::Deleted::Gone) => {
            let _ = state.store.forget(&state.client, agent_name).await;
            false
        }
        Ok(puppet::Deleted::Active) => false,
        Err(fault) => {
            eprintln!("what is left of a puppet could not be deleted: {fault}");
            matches!(fault, Fault::Settled(_))
        }
    };
    if !refused {
        state.spared.lock().await.remove(agent_name);
    }
}

/// Delete what is left of every making that did not finish: rule 6.
/// Nothing here fails the call it is made in.
async fn sweep(state: &Shared) {
    // The names are held while the table is read. A making has its name
    // here before its row is written and until after its row says it is
    // whole, so a row that is not whole and whose name is not here is no
    // making's.
    let left = {
        let mut spared = state.spared.lock().await;
        let mut left = state.store.unfinished(&state.client).await.unwrap_or_default();
        left.retain(|(_, agent_name)| spared.insert(agent_name.clone()));
        left
    };
    for (owner, agent_name) in left {
        clean(state, &owner, &agent_name).await;
    }
}

/// `create_puppet`: a puppet, made for the agent that asked.
///
/// The rules:
///
/// 1. The template is the puppet's image, of the mode asked for, with
///    the memory and the disk asked for beyond its own, and this tool
///    as the one it belongs to. One the same is used again, and one
///    that was deleted is made again.
/// 2. The puppet is kept before the civilization is asked to make it, so
///    that one half made is not lost, and an eager one that opens its
///    stream at once is known: see [`puppets`](crate::puppets).
/// 3. It is made from the template.
/// 4. It is given each tool asked for, in order. One that cannot be
///    given ends the making there.
/// 5. A failure at any step is this tool's error, and no puppet is
///    made: what was made of one is deleted, now or when it can be.
/// 6. The answer is `template` and `index`, which name the puppet;
///    `mode`; `memory` and `disk`, what it has in all, in bytes; and
///    `tools`, the tool templates it was given.
pub async fn create(state: &Shared, owner: Owner, parameters: Create) -> Result<Value, String> {
    let mode = parameters.mode;
    if !puppet::released(mode) {
        return Err(format!("this Puppeteer tool was built before the {} puppet's image was released, and has no image to make one of: a later release of it does", word(mode)));
    }
    let own = state.own.get().ok_or("this Puppeteer is not registered yet")?;
    let given = tools(parameters.tools)?;
    let reason = parameters.justification.as_str();
    let (extra_memory, extra_disk) = (parameters.extra_memory.unwrap_or(0), parameters.extra_disk.unwrap_or(0));
    sweep(state).await;
    // Rule 1.
    let template = puppet::make_template(state, &owner, reason, puppet::template(mode, extra_memory, extra_disk, own)).await.map_err(|why| format!("no puppet was made: {why}"))?;
    // Rule 2.
    let kept = Puppet { agent_name: agent_name(mode), mode, template: template.clone(), index: None, extra_memory, extra_disk, created: 0 };
    state.spared.lock().await.insert(kept.agent_name.clone());
    if let Err(why) = state.store.begin(&state.client, &owner, &kept).await {
        state.spared.lock().await.remove(&kept.agent_name);
        return Err(format!("no puppet was made: {why}"));
    }
    // Rule 3.
    let mut outcome = puppet::make(state, &owner, reason, &template, &kept.agent_name).await;
    // Rule 4.
    if let Ok(index) = outcome {
        for tool in &given {
            if let Err(refused) = puppet::give(state, &owner, reason, puppet::named(&kept.agent_name, Some((&template, index))), tool).await {
                outcome = Err(puppet::Unmade { left: true, why: format!("it could not be given the tool {tool}: {refused}") });
                break;
            }
        }
    }
    if let Ok(index) = outcome
        && let Err(why) = state.store.created(&state.client, &kept.agent_name, index).await
    {
        outcome = Err(puppet::Unmade { left: true, why });
    }
    match outcome {
        Ok(index) => {
            state.spared.lock().await.remove(&kept.agent_name);
            // Rule 6.
            Ok(json!({ "template": template, "index": index, "mode": word(mode), "memory": puppet::MEMORY.saturating_add(extra_memory), "disk": puppet::DISK.saturating_add(extra_disk), "tools": given }))
        }
        // Rule 5.
        Err(unmade) => {
            if unmade.left {
                clean(state, &owner, &kept.agent_name).await;
            } else {
                let _ = state.store.forget(&state.client, &kept.agent_name).await;
                state.spared.lock().await.remove(&kept.agent_name);
            }
            Err(format!("no puppet was made: {}", unmade.why))
        }
    }
}

/// `list_puppets`: the puppets the calling agent made, as `puppets`,
/// by `template` and by `index` in each, with `more_before` and
/// `more_after`. Each has what is kept of it, and `running`, `in_run`
/// and `tools`, what the civilization says of it at this moment, where it
/// said, and `queued`, how many things it was handed are in its
/// queue. Where the civilization did not say, `live_error` is why. Where
/// the agent's last notice was refused, `notices_error` is why: see
/// [`notices`](crate::notices).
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
    let pool = state.store.pool(&state.client).await?;
    let queued = crate::queue::queued(pool, &owner).await?;
    // What the civilization says is beside what is kept, and a puppet is
    // listed without it where the civilization did not say.
    let keys: Vec<Key> = page.iter().filter_map(|kept| Some((kept.template.clone(), kept.index?))).collect();
    let (mut found, live_error) = match puppet::found(state, &owner, &keys).await {
        Ok(found) => (found, None),
        Err(fault) => (HashMap::new(), Some(fault.to_string())),
    };
    let mut stating = Vec::with_capacity(page.len());
    for (kept, key) in page.iter().zip(&keys) {
        // What kind of run it is in, the puppet itself says, over its
        // stream.
        let run = match state.links.of(key).await {
            Some(link) => link.running().await,
            None => None,
        };
        stating.push(stated(kept, found.remove(key), run.as_ref().map(|running| running.kind()), queued.get(key).copied().unwrap_or(0)));
    }
    let mut answer = page::answered("puppets", stating, more_before, more_after);
    if let Some(why) = live_error {
        answer["live_error"] = json!(why);
    }
    if let Some(why) = crate::queue::refusal(pool, &owner).await? {
        answer["notices_error"] = json!(why);
    }
    Ok(answer)
}

/// The calling agent's puppet `one`, or that it has none such.
async fn kept(state: &Shared, owner: &Owner, one: &One) -> Result<Puppet, String> {
    let template = one.template.trim();
    state.store.one(&state.client, owner, template, one.index).await?.ok_or_else(|| format!("this agent has no puppet {} of the template {template}: `list_puppets` lists the ones it has", one.index))
}

/// The calling agent's puppet `one` and the tool template `tool`, as the
/// civilization is asked about them.
async fn tooling(state: &Shared, owner: &Owner, one: One, tool: &str) -> Result<(diverge_sdk::civilization::reference::Agent, String), String> {
    let tool = id("`tool`", tool)?;
    let kept = kept(state, owner, &one).await?;
    Ok((puppet::named(&kept.agent_name, Some((&kept.template, one.index))), tool))
}

/// `add_tool`: the calling agent's puppet is given the tool of a tool
/// template, by its id. It has the tool from then on, and
/// where the puppet is running it is served the tool at once. One it
/// has already is left as it is. The answer is `added`, true.
pub async fn add_tool(state: &Shared, owner: Owner, parameters: Give) -> Result<Value, String> {
    let (agent, tool) = tooling(state, &owner, One { template: parameters.template, index: parameters.index }, &parameters.tool).await?;
    puppet::give(state, &owner, &parameters.justification, agent, &tool).await.map_err(|refused| format!("the puppet was not given the tool {tool}: {refused}"))?;
    Ok(json!({ "added": true }))
}

/// `remove_tool`: the tool of a tool template is taken from the
/// calling agent's puppet, by its id. It has the tool no more, in a
/// run or out of one, and has it again with its data where it is given it
/// again. The answer is `removed`, true.
pub async fn remove_tool(state: &Shared, owner: Owner, parameters: Tooling) -> Result<Value, String> {
    let (agent, tool) = tooling(state, &owner, One { template: parameters.template, index: parameters.index }, &parameters.tool).await?;
    puppet::take(state, &owner, agent, &tool).await.map_err(|refused| format!("the tool {tool} was not taken from the puppet: {refused}"))?;
    Ok(json!({ "removed": true }))
}

/// `delete_puppet`: the calling agent's puppet, deleted from the
/// civilization.
///
/// The rules:
///
/// 1. A puppet in a run is not deleted, and nothing is done: that is
///    this tool's error. It is deleted once the run has ended.
/// 2. Otherwise it is deleted, an eager one as a lazy one. One the
///    civilization no longer has is deleted already.
/// 3. The answer is `deleted`, true.
pub async fn delete(state: &Shared, owner: Owner, parameters: Delete) -> Result<Value, String> {
    let kept = kept(state, &owner, &One { template: parameters.template, index: parameters.index }).await?;
    let agent = puppet::named(&kept.agent_name, Some((&kept.template, parameters.index)));
    match puppet::delete(state, &owner, agent, Why::Asked(&parameters.justification)).await.map_err(|why| format!("the puppet was not deleted: {why}"))? {
        // Rule 1.
        puppet::Deleted::Active => Err(format!("the puppet {} of the template {} is in a run, or a tool of its own is in a call, and a puppet is deleted only while neither is: nothing was done. `end_run` ends its run", parameters.index, kept.template)),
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
        let create: Create = serde_json::from_value(json!({ "mode": "lazy", "justification": "to try a tool" })).expect("a mode");
        assert_eq!((create.mode, create.tools.len(), create.extra_memory, create.extra_disk), (Mode::Lazy, 0, None, None));
        assert!(serde_json::from_value::<Create>(json!({ "mode": "eager", "tools": ["ab".repeat(32)], "extra_memory": 1024, "extra_disk": 0, "justification": "why" })).is_ok());
        // What asks to be authorized says why.
        let name = |more: Value| { let mut named = json!({ "template": "ab", "index": 0 }); named.as_object_mut().expect("an object").extend(more.as_object().expect("an object").clone()); named };
        assert!(serde_json::from_value::<Create>(json!({ "mode": "lazy" })).is_err());
        assert!(serde_json::from_value::<Give>(name(json!({ "tool": "cd" }))).is_err());
        assert!(serde_json::from_value::<Give>(name(json!({ "tool": "cd", "justification": "why" }))).is_ok());
        assert!(serde_json::from_value::<Delete>(name(json!({}))).is_err());
        assert!(serde_json::from_value::<Delete>(name(json!({ "justification": "why" }))).is_ok());
        // The mode is stated, and is one of the two.
        assert!(serde_json::from_value::<Create>(json!({ "justification": "why" })).is_err());
        assert!(serde_json::from_value::<Create>(json!({ "mode": "keen", "justification": "why" })).is_err());
        // A puppet takes no name, no volume, and nothing else.
        assert!(serde_json::from_value::<Create>(json!({ "mode": "lazy", "justification": "why", "name": "main" })).is_err());
        assert!(serde_json::from_value::<Create>(json!({ "mode": "lazy", "justification": "why", "volume_mounts": [] })).is_err());
        assert!(serde_json::from_value::<List>(json!({})).is_ok());
        assert!(serde_json::from_value::<List>(json!({ "template": "ab", "after": 3 })).is_ok());
        // A puppet is named by both, and by nothing else.
        assert!(serde_json::from_value::<One>(json!({ "template": "ab", "index": 0 })).is_ok());
        assert!(serde_json::from_value::<One>(json!({ "index": 0 })).is_err());
        assert!(serde_json::from_value::<One>(json!({ "template": "ab" })).is_err());
        // A tool is taken by the puppet and the tool template.
        assert!(serde_json::from_value::<Tooling>(json!({ "template": "ab", "index": 0, "tool": "cd".repeat(32) })).is_ok());
        assert!(serde_json::from_value::<Tooling>(json!({ "template": "ab", "index": 0 })).is_err());
    }

    #[test]
    fn a_puppet_is_made_under_a_name_no_other_has() {
        let (one, other) = (agent_name(Mode::Lazy), agent_name(Mode::Lazy));
        assert!(one.starts_with("puppet-lazy-") && one.len() == "puppet-lazy-".len() + 16, "{one}");
        assert_ne!(one, other);
    }

    #[test]
    fn a_tool_is_a_templates_id_or_the_whole_is_refused() {
        let (one, other) = ("ab".repeat(32), "cd".repeat(32));
        // An id is taken trimmed, and the order asked for is kept.
        assert_eq!(tools(vec![format!(" {one} "), other.clone()]).expect("two"), [one.clone(), other.clone()]);
        assert!(tools(vec![one.clone(), "sha256:bb".to_string()]).is_err_and(|why| why.starts_with("`tools[1]` is not a tool template's id")));
        assert!(tools(vec![one.clone(), other, one.clone()]).is_err_and(|why| why.starts_with("`tools[2]` is listed twice")));
        assert!(id("`tool`", &format!("{}/name", "ab".repeat(30))).is_err());
    }

    #[test]
    fn a_puppet_is_listed_with_the_tools_the_civilization_says_it_has() {
        let kept = Puppet { agent_name: "puppet-eager-0".to_string(), mode: Mode::Eager, template: "t".to_string(), index: Some(2), extra_memory: 1024, extra_disk: 0, created: 7 };
        // Where the civilization did not say, a puppet is listed without what only it knows.
        assert_eq!(stated(&kept, None, None, 0), json!({ "template": "t", "index": 2, "mode": "eager", "memory": puppet::MEMORY + 1024, "disk": puppet::DISK, "created": 7, "queued": 0 }));
        let told = stated(&kept, Some(puppet::Found { running: true, in_run: true, tools: vec!["ab".repeat(32)] }), Some("chat"), 3);
        assert_eq!(told["queued"], 3);
        assert_eq!((told["running"].clone(), told["in_run"].clone(), told["run"].clone(), told["tools"].clone()), (json!(true), json!(true), json!("chat"), json!(["ab".repeat(32)])));
    }
}
