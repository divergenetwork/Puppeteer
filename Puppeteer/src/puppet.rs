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
//! 2. **A puppet is made with this tool's own template**, as its
//!    `puppeteer` argument, and with nothing else: it declares this
//!    very tool, and connects to it. Every other tool it has is one
//!    this tool puts on its record, and takes off it: see [`give`] and
//!    [`take`].
//! 3. **A puppet has no volume and no mount.**
//! 4. **Every puppet this tool makes carries its tag**, and the civilization
//!    lets this tool act on what carries it and on nothing else: see
//!    [`register`](crate::register).

use diverge_sdk::civilization::create::Inner;
use diverge_sdk::civilization::endpoints::agents;
use diverge_sdk::civilization::endpoints::agents::create::client::request::{Image, Reference};
use diverge_sdk::civilization::endpoints::agents::templates::{AgentType, Template};
use diverge_sdk::civilization::patch::Operation;
use diverge_sdk::civilization::reference;
use diverge_sdk::shared::containers::dependencies::Template as Tool;
use puppeteer_agent_library::{Arguments, Mode};

use crate::state::Shared;

/// The digest that stands where a puppet's image is not released yet:
/// no image has it.
const PLACEHOLDER: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// The eager puppet's image, by its digest: rule 1.
///
/// Puppeteer-Agent-Eager 1.0.2. A puppet released again has another
/// digest: it goes here, and this tool is released after it.
pub const EAGER: &str = "sha256:2bdffa104ebf6ffa01e009dcffba7688f0d8bd54a078ae9068223f8835ce1399";

/// The lazy puppet's image, by its digest: rule 1.
///
/// Puppeteer-Agent-Lazy 1.0.2. A puppet released again has another
/// digest: it goes here, and this tool is released after it.
pub const LAZY: &str = "sha256:ad2fc4a78f9d93842dd558b5e7b24a5853b25472fe694113b8d0a3742b95a20c";

/// The registry the puppets' images are fetched from.
pub const REGISTRY: &str = "registry.diverge.network";

/// The memory a puppet has with nothing more asked for, in bytes:
/// what each image's document says. 128 MiB.
pub const MEMORY: u64 = 134_217_728;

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
/// template is `puppeteer`: rules 2 and 3.
pub fn template(mode: Mode, extra_memory: u64, extra_disk: u64, puppeteer: Tool) -> Template {
    Template {
        r#type: AgentType::default(),
        image: Image { digest: digest(mode).to_string(), references: vec![Reference { registry: REGISTRY.to_string(), name: repository(mode).to_string() }] },
        extra_memory,
        extra_disk,
        // The puppet's own type, so that what is written is what it reads.
        arguments: serde_json::to_value(Arguments { puppeteer }).unwrap_or_default(),
        provider: None,
        fuse_file_mounts: Vec::new(),
        fuse_directory_mounts: Vec::new(),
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

/// Make the template `template`, or find it made already. It answers
/// the template's id: one made before, by this tool or by any other,
/// is the same template, since its id is its contents.
pub async fn make_template(state: &Shared, template: Template) -> Result<String, String> {
    use agents::templates::create::client::execute::execute;
    use agents::templates::create::client::request::Frame as Request;
    use agents::templates::create::server::response::Frame as Answer;
    let request = &Request { template, relay: None };
    match state.civilization.open(&state.client, "the puppet's template", |handle| async move { execute(&handle, request).await }).await? {
        Answer::Created(id) | Answer::Exists(id) => Ok(id),
        Answer::Forbidden => Err("the civilization does not let this tool make an agent template".to_string()),
        Answer::Error(error) => Err(format!("the puppet's template could not be made: {}", error.0)),
    }
}

/// A puppet that was not made whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmade {
    /// Whether the civilization has an agent of it all the same: one made,
    /// and then not tagged or not found.
    pub left: bool,
    /// Why.
    pub why: String,
}

/// Make a puppet from the template `template`, with the name
/// `agent_name`, which no agent on the civilization has; tag it `tag`; and
/// answer its number among the agents of that template.
///
/// The civilization answers an agent made with nothing of it, so it is made
/// with a name and then asked for by that name. It is tagged before it
/// is asked for: this tool may ask only for what carries its tag.
pub async fn make(state: &Shared, template: &str, agent_name: &str, tag: &str) -> Result<u64, Unmade> {
    let unmade = |left: bool| move |why: String| Unmade { left, why };
    use agents::create::client::execute::execute;
    use agents::create::client::request::Frame as Request;
    use agents::create::server::response::Frame as Answer;
    let request = &Request { inner: Inner { template: template.to_string(), provider: None, volume_mounts: Vec::new(), fuse_file_mounts: Vec::new(), fuse_directory_mounts: Vec::new() }, name: Some(agent_name.to_string()), relay: None };
    match state.civilization.open(&state.client, "the puppet", |handle| async move { execute(&handle, request).await }).await.map_err(unmade(false))? {
        Answer::Created => {}
        Answer::InUse => return Err(unmade(false)(format!("an agent on the civilization is named {agent_name} already"))),
        Answer::Forbidden => return Err(unmade(false)("the civilization does not let this tool make an agent".to_string())),
        Answer::Error(error) => return Err(unmade(false)(format!("the puppet could not be made: {}", error.0))),
    }
    use agents::tag::client::execute::execute as tagging;
    use agents::tag::client::request::Frame as Tag;
    use agents::tag::server::response::Frame as Tagged;
    let request = &Tag { agent: named(agent_name, None), tags: vec![tag.to_string()], relay: None };
    match state.civilization.open(&state.client, "the puppet", |handle| async move { tagging(&handle, request).await }).await.map_err(unmade(true))? {
        Tagged::Tagged => {}
        Tagged::NotFound => return Err(unmade(false)("the puppet was made, and is gone".to_string())),
        Tagged::Forbidden => return Err(unmade(true)("the civilization does not let this tool tag the puppet it made".to_string())),
        Tagged::Error(error) => return Err(unmade(true)(format!("the puppet could not be tagged: {}", error.0))),
    }
    match get(state, named(agent_name, None)).await.map_err(unmade(true))? {
        Some(found) => Ok(found.index),
        None => Err(unmade(false)("the puppet was made, and is gone".to_string())),
    }
}

/// What the civilization says of a puppet now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its number among the agents of its template.
    pub index: u64,
    /// Whether its container is running.
    pub running: bool,
    /// Whether it is in a run.
    pub in_run: bool,
    /// The tools its record lists, each by its template's id, in
    /// order.
    pub tools: Vec<String>,
}

/// The puppet `agent`, as the civilization has it now, or `None` where it
/// has none.
pub async fn get(state: &Shared, agent: reference::Agent) -> Result<Option<Found>, String> {
    use agents::get::client::execute::execute;
    use agents::get::client::request::Frame as Request;
    use agents::get::server::response::Frame as Answer;
    let request = &Request { agent, relay: None };
    match state.civilization.open(&state.client, "the puppet", |handle| async move { execute(&handle, request).await }).await? {
        // An agent deleted, still held elsewhere, is no puppet.
        Answer::Found(item) => Ok(item.agent().map(|found| Found { index: found.index, running: found.deployed, in_run: found.active, tools: found.tools.keys().cloned().collect() })),
        Answer::NotFound => Ok(None),
        Answer::Forbidden => Err("the civilization does not let this tool read the puppet".to_string()),
        Answer::Error(error) => Err(format!("the puppet could not be read: {}", error.0)),
    }
}

/// Whether `id` reads as a tool template's id: 64 lowercase hex
/// digits. It is what a path in an agent's `tools` is made of, so
/// nothing else is ever put in one.
pub fn is_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// What giving a puppet a tool, or taking one, came to, where it was
/// not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The puppet has a call or a read into that tool unanswered: the
    /// civilization takes no tool from an agent in the middle of one.
    Active,
    /// The civilization does not let this tool do it: the tool template is
    /// not one its arguments allow.
    Forbidden,
    /// The civilization has no tool template of that id.
    NoTemplate,
    /// The civilization has no such puppet.
    NoPuppet,
    /// Anything else, in the civilization's words.
    Failed(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Active => f.write_str("the puppet has a call or a read into that tool unanswered: it is taken once that is answered"),
            Refused::Forbidden => f.write_str("this Puppeteer tool is not allowed that tool template: its own `tools` argument says which it may give its puppets"),
            Refused::NoTemplate => f.write_str("the civilization has no tool template of that id: a tool template is made before it is given"),
            Refused::NoPuppet => f.write_str("the civilization has no such puppet any more"),
            Refused::Failed(why) => f.write_str(why),
        }
    }
}

/// One change to the tools the puppet `agent`'s record lists, of the
/// tool template `id`, which reads as one: see [`is_id`]. The civilization
/// judges it by this tool's leave to give and take tools, and by
/// nothing else, so a puppet is changed in or out of a run alike.
async fn listed(state: &Shared, agent: reference::Agent, id: &str, operation: Operation) -> Result<(), Refused> {
    use agents::edit::client::execute::execute;
    use agents::edit::client::request::Frame as Request;
    use agents::edit::server::response::{Frame as Answer, ToolRefusal};
    let request = &Request { agent, patch: vec![operation], relay: None };
    match state.civilization.open(&state.client, "the puppet", |handle| async move { execute(&handle, request).await }).await.map_err(Refused::Failed)? {
        Answer::Edited => Ok(()),
        Answer::PartlyEdited { failed } => Err(match failed.into_iter().find(|failure| failure.template == id).map(|failure| failure.reason) {
            Some(ToolRefusal::Active) => Refused::Active,
            Some(ToolRefusal::Forbidden) => Refused::Forbidden,
            Some(ToolRefusal::NotFound) => Refused::NoTemplate,
            Some(ToolRefusal::Error(error)) => Refused::Failed(error.0.to_string()),
            None => Refused::Failed("the civilization did not say what came of it".to_string()),
        }),
        Answer::NotFound => Err(Refused::NoPuppet),
        Answer::Forbidden => Err(Refused::Forbidden),
        Answer::Active => Err(Refused::Active),
        Answer::InUse => Err(Refused::Failed("the civilization says a name is taken, and no name was given".to_string())),
        Answer::Error(error) => Err(Refused::Failed(error.0.to_string())),
    }
}

/// The path of the tool template `id` among an agent's `tools`.
fn path(id: &str) -> String {
    format!("/tools/{id}")
}

/// Give the puppet `agent` the tool of the template `id`: its record
/// lists it from now on. One it lists already is left as it is.
pub async fn give(state: &Shared, agent: reference::Agent, id: &str) -> Result<(), Refused> {
    listed(state, agent, id, Operation::Add { path: path(id), value: serde_json::json!({}) }).await
}

/// Take the tool of the template `id` from the puppet `agent`: its
/// record lists it no more.
pub async fn take(state: &Shared, agent: reference::Agent, id: &str) -> Result<(), Refused> {
    listed(state, agent, id, Operation::Remove { path: path(id) }).await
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

/// Delete the puppet `agent`: its container stopped, an eager one's
/// kept no longer, and what was its alone gone with it.
pub async fn delete(state: &Shared, agent: reference::Agent) -> Result<Deleted, String> {
    use agents::delete::client::execute::execute;
    use agents::delete::client::request::Frame as Request;
    use agents::delete::server::response::Frame as Answer;
    let request = &Request { agent, relay: None };
    match state.civilization.open(&state.client, "the puppet", |handle| async move { execute(&handle, request).await }).await? {
        Answer::Deleted | Answer::NotFound => Ok(Deleted::Gone),
        Answer::Active => Ok(Deleted::Active),
        Answer::Forbidden => Err("the civilization does not let this tool delete the puppet".to_string()),
        Answer::Error(error) => Err(format!("the puppet could not be deleted: {}", error.0)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A tool template of the image `digest`.
    fn tool(digest: &str) -> Tool {
        serde_json::from_value(json!({ "image": { "digest": digest }, "extra_memory": 0, "extra_disk": 0, "arguments": {} })).expect("a template")
    }

    #[test]
    fn both_puppets_images_are_released() {
        for mode in [Mode::Eager, Mode::Lazy] {
            assert!(released(mode), "the tool is not released with a placeholder");
            assert!(digest(mode).strip_prefix("sha256:").is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())));
        }
        assert_ne!(EAGER, LAZY);
    }

    #[test]
    fn a_puppet_is_made_with_this_tool_and_nothing_else() {
        let template = serde_json::to_value(template(Mode::Lazy, 0, 1024, tool("sha256:aa"))).expect("JSON");
        assert_eq!(template["type"], "agent");
        assert_eq!(template["image"], json!({ "digest": LAZY, "references": [{ "registry": REGISTRY, "name": "diverge/puppeteer-agent-lazy" }] }));
        assert_eq!((template["extra_memory"].clone(), template["extra_disk"].clone()), (json!(0), json!(1024)));
        assert_eq!(template["arguments"]["puppeteer"]["image"]["digest"], "sha256:aa");
        assert_eq!(template["arguments"].as_object().map(|arguments| arguments.len()), Some(1));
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
    fn a_tool_is_given_by_its_templates_id_and_nothing_else_is_a_path() {
        assert!(is_id(&"0f".repeat(32)));
        for no in ["", "abc", &"0F".repeat(32), &"0g".repeat(32), &format!("{}/name", "0f".repeat(30)), &"0f".repeat(33)] {
            assert!(!is_id(no), "{no}");
        }
        assert_eq!(path(&"0f".repeat(32)), format!("/tools/{}", "0f".repeat(32)));
        assert!(Refused::Forbidden.to_string().contains("`tools` argument"));
    }

    #[test]
    fn a_puppet_is_named_by_its_number_once_that_is_known() {
        assert_eq!(serde_json::to_value(named("puppet-main-1a2b3c4d", None)).expect("JSON"), json!({ "name": "puppet-main-1a2b3c4d" }));
        assert_eq!(serde_json::to_value(named("puppet-main-1a2b3c4d", Some(("abc", 3)))).expect("JSON"), json!({ "template": "abc", "index": 3 }));
    }
}
