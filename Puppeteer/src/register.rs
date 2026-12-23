//! `POST /register`: the registration, once, and what the tool asks of
//! the civilization.

use std::sync::OnceLock;

use axum::Json;
use axum::http::StatusCode;
use diverge_sdk::container_proxy::inside::register::request::Request;
use diverge_sdk::container_proxy::inside::register::response::Response;
use diverge_sdk::civilization::key::Owner;
use diverge_sdk::shared::containers::dependencies::Template;
use diverge_sdk::shared::containers::request::Which;
use diverge_sdk::shared::permission::{self, Grant, Tagging, Tags, agents, agents_templates, tools_templates};
use serde_json::{Value, json};

use crate::arguments::Arguments;

/// The one registration.
static REGISTERED: OnceLock<Request> = OnceLock::new();

/// Told once, at the registration, for the one that waits for it.
static READY: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Wait until the tool is registered: nothing of the proxy's is
/// reached before. One waits, the clock: see
/// [`notices`](crate::notices).
pub async fn registered() {
    if REGISTERED.get().is_none() {
        READY.notified().await;
    }
}

/// How much of the tool's own template id its tag carries.
const TAGGED: usize = 16;

/// The tag on every puppet a tool of the template `template` makes:
/// that tool's own, so that one Puppeteer tool is given no leave over
/// another's puppets.
fn tag_of(template: &str) -> String {
    format!("puppeteer-{}", template.get(..TAGGED).unwrap_or(template))
}

/// The tag on every puppet this tool makes.
pub fn tag() -> Result<String, String> {
    REGISTERED.get().map(|request| tag_of(&request.template)).ok_or_else(|| "the tool is not registered yet".to_string())
}

/// This tool, as a puppet declares it: its tool template. The rules:
///
/// 1. **The tool is one for every agent that has its template.** A
///    puppet reaches the tool it belongs to as that, and so one that
///    is some one agent's own makes no puppet.
/// 2. **Its template is its image and its arguments, with nothing
///    beyond them.** That is all a registration says of it. A tool
///    whose template has more, extra memory or disk, a mount or an
///    exposure, has no way to learn what, and so no way to tell a
///    puppet which tool it is: the template built here is then not
///    its own, by its id, and it makes no puppet.
pub fn own() -> Result<Template, String> {
    let request = REGISTERED.get().ok_or_else(|| "the tool is not registered yet".to_string())?;
    // Rule 1.
    if request.which != Which::Owner(Owner::Template) {
        return Err("this Puppeteer tool is one agent's own, and a puppet reaches only one that is shared by every agent that has its template".to_string());
    }
    // Rule 2.
    let template = Template {
        image: request.image.clone(),
        extra_memory: 0,
        extra_disk: 0,
        arguments: request.arguments.clone(),
        provider: None,
        fuse_file_mounts: Vec::new(),
        fuse_directory_mounts: Vec::new(),
        agent_fuse_file_mounts: Vec::new(),
        agent_fuse_directory_mounts: Vec::new(),
        expose: Vec::new(),
    };
    if puppeteer_agent_library::id_of(&template) != request.template {
        return Err("this Puppeteer tool's template has extra memory, extra disk, a mount or an exposure, and it cannot tell a puppet which tool it is then: make its template with its image, its arguments, 0 for both extras, and nothing else".to_string());
    }
    Ok(template)
}

/// What the tool asks of the civilization, and nothing else. A container
/// has no leave over what it made by having made it, so every puppet
/// this tool makes it tags, and it asks for leave over what carries
/// its tag:
///
/// 1. To make an agent template, and an agent. A puppet's template is
///    made when the first puppet of it is, and is found made after.
/// 2. To put its own tag, and no other, on an agent that has never
///    run: a puppet just made is one, and has no tag to be reached by
///    yet.
/// 3. Over the agents that carry its tag: to read and delete them.
/// 4. To send a message to the agents that have it: an agent is told
///    so that its puppets' queues hold something. See
///    [`notices`](crate::notices).
/// 5. To give a tool to an agent that carries its tag, and to take
///    one: of the tool templates `tools` reaches, which is the
///    arguments' to say, and of no other. Where the arguments allow
///    none, this is not asked for at all.
fn permissions(tag: String, tools: Option<tools_templates::Within>) -> Vec<Grant> {
    let tagged = || agents::Within::Only(Tags { all_tags: vec![tag.clone()], any_tags: Vec::new() });
    let mut permissions = vec![
        Grant::AgentsTemplates(agents_templates::Permission::Make(vec![agents_templates::Make::Create])),
        Grant::Agents(agents::Permission::Make(vec![agents::Make::Create])),
        Grant::Agents(agents::Permission::Tags { actions: vec![Tagging::Tag], within: agents::Within::NeverActive, tags: permission::Within::Only(vec![tag.clone()]) }),
        Grant::Agents(agents::Permission::Over { actions: vec![agents::Over::Get, agents::Over::Delete], within: tagged() }),
        Grant::Agents(agents::Permission::Over { actions: vec![agents::Over::Message], within: agents::Within::Attached }),
    ];
    // Rule 5.
    if let Some(within) = tools {
        permissions.push(Grant::ToolsTemplates(tools_templates::Permission::Attach { actions: vec![tools_templates::Attach::Attach, tools_templates::Attach::Detach], within, agents: tagged() }));
    }
    permissions
}

/// `POST /register`. The rules:
///
/// 1. Arguments that are not [`Arguments`], or whose `tools` is tags
///    that name no tag, are `400`, with why: this is the only check
///    of them there is, and what it says is what a person reads as
///    the tool's start error.
/// 2. A second registration is `409`, whatever it carries.
/// 3. Otherwise `200`, with [`permissions`]. A tool declares no
///    tools.
///
/// Nothing of the proxy's is touched here: the database and the
/// civilization are reached on first use.
pub async fn register(Json(request): Json<Request>) -> Result<(StatusCode, Json<Response>), (StatusCode, Json<Value>)> {
    // Rule 1.
    let arguments = serde_json::from_value::<Arguments>(request.arguments.clone()).map_err(|error| (StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": error.to_string() }))))?;
    if let Some(why) = arguments.tools.refused() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": why }))));
    }
    let tag = tag_of(&request.template);
    // Rule 2.
    if REGISTERED.set(request).is_err() {
        return Err((StatusCode::CONFLICT, Json(json!({ "kind": "registered", "error": "already registered, and it never changes" }))));
    }
    READY.notify_one();
    // Rule 3.
    Ok((StatusCode::OK, Json(Response { dependencies: Vec::new(), permissions: permissions(tag, arguments.tools.within()) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_asks_for_its_own_puppets_and_no_others() {
        let tag = tag_of(&"ab".repeat(32));
        assert_eq!(tag, "puppeteer-abababababababab");
        let own = json!([
            { "agents_templates": ["create"] },
            { "agents": ["create"] },
            { "agents": { "actions": ["tag"], "within": "never_active", "tags": [tag] } },
            { "agents": { "actions": ["get", "delete"], "within": { "all_tags": [tag] } } },
            { "agents": { "actions": ["message"], "within": "attached" } },
        ]);
        // Allowed no tool, it asks to give none.
        assert_eq!(serde_json::to_value(permissions(tag.clone(), None)).expect("JSON"), own);
        // Allowed some, it asks to give and take those, to its own puppets and no other agent.
        let listed = tools_templates::Within::Listed(tools_templates::Listed { ids: vec!["cd".repeat(32)] });
        let asked = serde_json::to_value(permissions(tag.clone(), Some(listed))).expect("JSON");
        assert_eq!(asked.as_array().map(|grants| &grants[..5]), own.as_array().map(Vec::as_slice));
        assert_eq!(asked[5], json!({ "tools_templates": { "actions": ["attach", "detach"], "within": { "ids": ["cd".repeat(32)] }, "agents": { "all_tags": [tag] } } }));
    }
}
