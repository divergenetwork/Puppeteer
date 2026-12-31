//! A puppet, as the civilization has it: the template it is made from, and
//! each thing asked of the civilization about one.
//!
//! A puppet is an agent of one of the two puppet images. This tool
//! makes it and deletes it again, through the civilization, as itself.
//!
//! The rules:
//!
//! 1. **The two images are named here, by their digests**: see
//!    [`EAGER`] and [`LAZY`]. A release of a puppet this tool is to
//!    make is a new digest here, and a release of this tool.
//! 2. **A puppet's template names this very tool, three times**: as its
//!    `puppeteer` argument, which is what the puppet connects to; as the
//!    one tool it lists, so that the puppet always has it; and as its
//!    authorizer, which lets a puppet do that and nothing more: see
//!    [`authorizer`](crate::authorizer). Every other tool a puppet has is
//!    one this tool attaches to it, and detaches: see [`give`] and
//!    [`take`].
//! 3. **A tool taken from a puppet is kept, with its data**, and the
//!    puppet has it again as it was where it is given it again. The tools
//!    that are a puppet's own are deleted with it.
//! 4. **Every request says why it is made, and for which agent.** The
//!    authorizer that judges it sees this tool asking, and not the agent
//!    behind it. A refusal is respected: see [`once_more`] for the one
//!    thing that is asked again.

use std::collections::HashMap;

use diverge_sdk::civilization::authorizer::{self, Authorizer};
use diverge_sdk::civilization::create::Inner;
use diverge_sdk::civilization::endpoints::agents;
use diverge_sdk::civilization::endpoints::agents::create::client::request::{Image, Reference};
use diverge_sdk::civilization::endpoints::agents::templates::{AgentType, Template};
use diverge_sdk::civilization::key::exact;
use diverge_sdk::civilization::reference;
use futures_util::StreamExt as _;
use puppeteer_agent_library::{Arguments, Mode};

use crate::fault::{Fault, once_more, said};
use crate::link::Key;
use crate::puppets::Owner;
use crate::state::Shared;

/// The digest that stands where a puppet's image is not released yet:
/// no image has it.
const PLACEHOLDER: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// The eager puppet's image, by its digest: rule 1.
///
/// Puppeteer-Agent-Eager 1.0.6. A puppet released again has another
/// digest: it goes here, and this tool is released after it.
pub const EAGER: &str = "sha256:e96b52a69378395693f10ad785200f3613baacd73856bbfd09a5ab6b72cc15c9";

/// The lazy puppet's image, by its digest: rule 1.
///
/// Puppeteer-Agent-Lazy 1.0.6. A puppet released again has another
/// digest: it goes here, and this tool is released after it.
pub const LAZY: &str = "sha256:2e8d361aa3895789d2b09194e522532dbbf7c245896bcdf0fa340bc8fbcf4575";

/// The registry the puppets' images are fetched from.
pub const REGISTRY: &str = "registry.diverge.network";

/// The memory a puppet has with nothing more asked for, in bytes:
/// what each image's document says. 96 MiB.
pub const MEMORY: u64 = 100_663_296;

/// The disk a puppet has with nothing more asked for, in bytes: what
/// each image's document says. 256 MiB.
pub const DISK: u64 = 268_435_456;

/// The digest of the puppet of `mode`.
pub fn digest(mode: Mode) -> &'static str {
    match mode {
        Mode::Eager => EAGER,
        Mode::Lazy => LAZY,
    }
}

/// The repository of the puppet of `mode`, at [`REGISTRY`]. It is no
/// part of a template's id: a reference says where the bytes are, not
/// what the agent is.
pub fn repository(mode: Mode) -> &'static str {
    match mode {
        Mode::Eager => "diverge/puppeteer-agent-eager",
        Mode::Lazy => "diverge/puppeteer-agent-lazy",
    }
}

/// Whether the image of the puppet of `mode` is released, and so can
/// be made an agent of.
pub fn released(mode: Mode) -> bool {
    digest(mode) != PLACEHOLDER
}

/// The template of a puppet of `mode`, with `extra_memory` and
/// `extra_disk` bytes beyond its image's own, made by the tool whose
/// template's id is `own`: rule 2.
pub fn template(mode: Mode, extra_memory: u64, extra_disk: u64, own: &str) -> Template {
    Template {
        r#type: AgentType::default(),
        image: Image { digest: digest(mode).to_string(), references: vec![Reference { registry: REGISTRY.to_string(), name: repository(mode).to_string() }] },
        extra_memory,
        extra_disk,
        // The puppet's own type, so that what is written is what it reads.
        arguments: serde_json::to_value(Arguments { puppeteer: own.to_string() }).unwrap_or_default(),
        authorizer: Authorizer::Template(authorizer::Template { template: own.to_string() }),
        tools: vec![own.to_string()],
    }
}

/// A puppet, as a request names it: by its template and its number
/// where the number is known, and by its name where it is not yet.
pub fn named(agent_name: &str, placed: Option<(&str, u64)>) -> reference::Agent {
    match placed {
        Some((template, index)) => reference::Agent::TemplateIndex { template: template.to_string(), index },
        None => reference::Agent::Name { name: agent_name.to_string() },
    }
}

/// One request, asked and its answer read: the frame of `$endpoint`, and
/// what each answer comes to. Its refusals are read here alike for every
/// request, as refusals to let this tool do `$doing`.
macro_rules! asked {
    ($state:ident, $endpoint:path, $doing:expr, $request:expr, { $($answer:pat => $come:expr),+ $(,)? }) => {{
        use $endpoint as endpoint;
        use endpoint::server::response::Frame as Answer;
        use endpoint::client::request::Frame as Request;
        let request = &{ $request };
        once_more(|| async move {
            let answered = $state.civilization.ask(&$state.client, |handle| async move { endpoint::client::execute::execute(&handle, request).await }).await?;
            match answered {
                $($answer => $come,)+
                Answer::Unauthorized => Err(Fault::refused($doing, None)),
                Answer::UnauthorizedWithMessage(message) => Err(Fault::refused($doing, Some(message))),
                Answer::UnauthorizedWithError(error) => Err(Fault::undecided($doing, &error)),
                Answer::Error(error) => Err(Fault::failed($doing, &error)),
            }
        })
        .await
    }};
}

/// Make the template `template`, for `owner`, whose reason is `reason`,
/// or find it made already. It answers the template's id: one made
/// before is the same template, since its id is its contents.
pub async fn make_template(state: &Shared, owner: &Owner, reason: &str, template: Template) -> Result<String, Fault> {
    asked!(state, agents::templates::create, "make a puppet's template", Request { justification: Some(format!("To make the template of a puppet for the agent {owner}. The agent's reason: {reason}")), relay: None, template: template.clone() }, {
        Answer::Created(id) | Answer::Exists(id) => Ok(id),
        Answer::AuthorizerNotFound | Answer::ToolTemplateNotFound { .. } => Err(Fault::Settled("the civilization has no record of this Puppeteer's own template, which a puppet's names".to_string())),
    })
}

/// A puppet that was not made whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmade {
    /// Whether the civilization may have an agent of it all the same.
    pub left: bool,
    /// Why.
    pub why: String,
}

/// Make a puppet for `owner`, whose reason is `reason`, from the template
/// `template`, with the name `agent_name`, which no agent on the
/// civilization has; and answer its number among the agents of that
/// template.
///
/// Where it was asked for and no answer was read, it may be there all the
/// same: it is looked for by its name, and is made where it is found.
pub async fn make(state: &Shared, owner: &Owner, reason: &str, template: &str, agent_name: &str) -> Result<u64, Unmade> {
    let made: Result<u64, Fault> = asked!(state, agents::create, "make a puppet", Request { justification: Some(format!("To make a puppet for the agent {owner}. The agent's reason: {reason}")), relay: None, inner: Inner { template: template.to_string() }, name: Some(agent_name.to_string()) }, {
        Answer::Created(created) => Ok(created.index),
        Answer::InUse => Err(Fault::Settled(format!("an agent on the civilization is named {agent_name} already"))),
    });
    let why = match made {
        Ok(index) => return Ok(index),
        Err(Fault::Lost(why)) => why,
        Err(fault) => return Err(Unmade { left: false, why: fault.to_string() }),
    };
    match find(state, owner, agent_name).await {
        Ok(Some(index)) => Ok(index),
        Ok(None) => Err(Unmade { left: false, why }),
        Err(fault) => Err(Unmade { left: true, why: format!("{why}; and whether it was could not be seen: {fault}") }),
    }
}

/// The number of the puppet named `agent_name`, or `None` where the
/// civilization has none.
async fn find(state: &Shared, owner: &Owner, agent_name: &str) -> Result<Option<u64>, Fault> {
    asked!(state, agents::get, "read a puppet", Request { justification: Some(format!("To see whether a puppet for the agent {owner} was made.")), relay: None, agent: named(agent_name, None) }, {
        Answer::Found(found) => Ok(Some(found.index)),
        Answer::NotFound => Ok(None),
    })
}

/// What the civilization says of a puppet now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Whether its container is running.
    pub running: bool,
    /// Whether it is in a run.
    pub in_run: bool,
    /// The tools attached to it, each by its template's id, in order.
    pub tools: Vec<String>,
}

/// The puppets `keys` of `owner`, as the civilization has them now, in
/// one request: those it has.
pub async fn found(state: &Shared, owner: &Owner, keys: &[Key]) -> Result<HashMap<Key, Found>, Fault> {
    use agents::list::client::execute::execute;
    use agents::list::client::request::{Filter, Frame as Request};
    use agents::list::server::response::Frame as Answer;
    const DOING: &str = "list the agent's puppets";
    // A filter that names no agent is of every agent.
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    let agents = keys.iter().map(|(template, index)| exact::Agent { template: template.clone(), index: *index }).collect();
    let request = &Request { justification: Some(format!("To show the agent {owner} the state of its puppets.")), relay: None, filter: Filter { agents, ..Default::default() }, count: None };
    once_more(|| async move {
        let (mut answers, _cancel) = state.civilization.open(&state.client, |handle| async move { execute(&handle, request).await }).await?;
        let mut found = HashMap::new();
        loop {
            match answers.next().await {
                Some(Ok(Answer::Added(agent) | Answer::Changed(agent))) => {
                    found.insert((agent.template, agent.index), Found { running: agent.deployed, in_run: agent.active, tools: agent.tools.into_keys().collect() });
                }
                Some(Ok(Answer::Removed(agent))) => {
                    found.remove(&(agent.template, agent.index));
                }
                // The list is whole. Dropping it ends the watch.
                Some(Ok(Answer::Listed)) => return Ok(found),
                Some(Ok(Answer::Unauthorized)) => return Err(Fault::refused(DOING, None)),
                Some(Ok(Answer::UnauthorizedWithMessage(message))) => return Err(Fault::refused(DOING, Some(message))),
                Some(Ok(Answer::UnauthorizedWithError(error))) => return Err(Fault::undecided(DOING, &error)),
                Some(Ok(Answer::Error(error))) => return Err(Fault::Settled(format!("the civilization could not list the agent's puppets: {}", said(&error)))),
                Some(Err(error)) => return Err(Fault::Settled(format!("the list of the agent's puppets broke off: {error}"))),
                None => return Err(Fault::Settled("the list of the agent's puppets ended before it was whole".to_string())),
            }
        }
    })
    .await
}

/// Whether `id` reads as a tool template's id: 64 lowercase hex digits.
pub fn is_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// That the civilization has no such puppet.
fn gone() -> Fault {
    Fault::Settled("the civilization has no such puppet any more".to_string())
}

/// Give the puppet `agent` of `owner`, whose reason is `reason`, the tool
/// of the template `id`. One it has already is left as it is.
pub async fn give(state: &Shared, owner: &Owner, reason: &str, agent: reference::Agent, id: &str) -> Result<(), Fault> {
    asked!(state, agents::attach, "give a puppet that tool", Request { justification: Some(format!("To give a tool to a puppet of the agent {owner}. The agent's reason: {reason}")), relay: None, agent: agent.clone(), template: id.to_string() }, {
        Answer::Attached | Answer::InTemplate => Ok(()),
        Answer::NotFound => Err(gone()),
        Answer::TemplateNotFound => Err(Fault::Settled("the civilization has no tool template of that id: a tool template is made before it is given".to_string())),
    })
}

/// Take the tool of the template `id` from the puppet `agent` of `owner`:
/// rule 3.
pub async fn take(state: &Shared, owner: &Owner, agent: reference::Agent, id: &str) -> Result<(), Fault> {
    asked!(state, agents::detach, "take that tool from a puppet", Request { justification: Some(format!("To take a tool from a puppet of the agent {owner}, which asked for it.")), relay: None, agent: agent.clone(), templates: vec![id.to_string()] }, {
        Answer::Detached => Ok(()),
        Answer::NotFound => Err(gone()),
        Answer::Active { .. } => Err(Fault::Settled("the puppet has a call or a read into that tool unanswered: it is taken once that is answered".to_string())),
        Answer::InTemplate { .. } => Err(Fault::Settled("that is this Puppeteer itself, which a puppet always has".to_string())),
    })
}

/// What a delete came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deleted {
    /// The puppet is gone: deleted now, or not there to delete.
    Gone,
    /// It is in a run, or a tool that would go with it is in the
    /// middle of a call: the civilization deletes no agent that is, and
    /// nothing was done.
    Active,
}

/// Why a puppet is deleted.
#[derive(Debug, Clone, Copy)]
pub enum Why<'a> {
    /// The agent it is of asked, with this reason.
    Asked(&'a str),
    /// Its making did not finish.
    Unfinished,
}

/// Delete the puppet `agent` of `owner`: its container stopped, an eager
/// one's kept no longer, and the tools that are its own gone with it.
pub async fn delete(state: &Shared, owner: &Owner, agent: reference::Agent, why: Why<'_>) -> Result<Deleted, Fault> {
    let justification = match why {
        Why::Asked(reason) => format!("To delete a puppet of the agent {owner}. The agent's reason: {reason}"),
        Why::Unfinished => format!("To delete a puppet for the agent {owner} whose making did not finish."),
    };
    asked!(state, agents::delete, "delete a puppet", Request { justification: Some(justification), relay: None, agent: agent.clone() }, {
        Answer::Deleted | Answer::NotFound => Ok(Deleted::Gone),
        Answer::Active => Ok(Deleted::Active),
        Answer::InUse(_) => Err(Fault::Settled("a tool of the puppet's own is the authorizer of an account or a template, which has to name another first".to_string())),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn both_puppets_images_are_released() {
        for mode in [Mode::Eager, Mode::Lazy] {
            assert!(released(mode), "the tool is not released with a placeholder");
            assert!(digest(mode).strip_prefix("sha256:").is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())));
        }
        assert_ne!(EAGER, LAZY);
    }

    #[test]
    fn a_puppets_template_names_this_tool_and_nothing_else() {
        let template = serde_json::to_value(template(Mode::Lazy, 0, 1024, "own")).expect("JSON");
        assert_eq!(
            template,
            json!({
                "type": "agent",
                "image": { "digest": LAZY, "references": [{ "registry": REGISTRY, "name": "diverge/puppeteer-agent-lazy" }] },
                "extra_memory": 0,
                "extra_disk": 1024,
                "arguments": { "puppeteer": "own" },
                "authorizer": { "template": "own" },
                "tools": ["own"],
            })
        );
        // What is written is what a puppet reads.
        assert!(serde_json::from_value::<Arguments>(template["arguments"].clone()).is_ok());
    }

    #[test]
    fn the_baseline_is_what_the_puppets_documents_say() {
        for document in [include_str!("../../Puppeteer-Agent-Eager/.diverge/DIVERGE.md"), include_str!("../../Puppeteer-Agent-Lazy/.diverge/DIVERGE.md")] {
            let document = document.replace("\r\n", "\n");
            assert!(document.contains(&format!("\"memory\": {MEMORY},\n")), "a puppet's document states another memory");
            assert!(document.contains(&format!("\"disk\": {DISK},\n")), "a puppet's document states another disk");
        }
    }

    #[test]
    fn an_id_is_64_lowercase_hex_digits() {
        assert!(is_id(&"0f".repeat(32)));
        for no in ["", "abc", &"0F".repeat(32), &"0g".repeat(32), &format!("{}/name", "0f".repeat(30)), &"0f".repeat(33)] {
            assert!(!is_id(no), "{no}");
        }
    }

    #[test]
    fn a_puppet_is_named_by_its_number_once_that_is_known() {
        assert_eq!(serde_json::to_value(named("puppet-main-1a2b3c4d", None)).expect("JSON"), json!({ "name": "puppet-main-1a2b3c4d" }));
        assert_eq!(serde_json::to_value(named("puppet-main-1a2b3c4d", Some(("abc", 3)))).expect("JSON"), json!({ "template": "abc", "index": 3 }));
    }
}
