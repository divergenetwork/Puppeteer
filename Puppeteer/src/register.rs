//! `POST /register`: the registration, once.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use diverge_sdk::civilization::key::Owner;
use diverge_sdk::container_proxy::inside::register::request::Request;
use diverge_sdk::shared::containers::request::Which;
use serde_json::{Value, json};

use crate::arguments::Arguments;
use crate::state::Shared;

/// The id of this tool's own template: what a puppet names it by, in its
/// template and in its requests. The tool is one for every agent that
/// has its template, which is what its image's scope, `template`, makes
/// every tool of it: a registration that names an agent as its owner is
/// not one the civilization makes of this image.
fn own(request: &Request) -> Result<String, String> {
    match &request.which {
        Which::Owner(Owner::Template) => Ok(request.template.clone()),
        _ => Err("a Puppeteer is shared by every agent that has its template, and this registration names one agent as its owner".to_string()),
    }
}

/// `POST /register`. The rules:
///
/// 1. Arguments that are not [`Arguments`] are `400`, with why: this is
///    the only check of them there is, and what it says is what a person
///    reads as the tool's start error.
/// 2. A tool that is one agent's own is `400`: see [`own`].
/// 3. A second registration is `409`, whatever it carries.
/// 4. Otherwise `204`.
///
/// Nothing of the proxy's is touched here: the database and the
/// civilization are reached on first use.
pub async fn register(State(state): State<Shared>, Json(request): Json<Request>) -> Result<StatusCode, (StatusCode, Json<Value>)> {
    // Rule 1.
    serde_json::from_value::<Arguments>(request.arguments.clone()).map_err(|error| (StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": error.to_string() }))))?;
    // Rule 2.
    let own = own(&request).map_err(|why| (StatusCode::BAD_REQUEST, Json(json!({ "kind": "owner", "error": why }))))?;
    // Rule 3.
    if state.own.set(own).is_err() {
        return Err((StatusCode::CONFLICT, Json(json!({ "kind": "registered", "error": "already registered, and it never changes" }))));
    }
    // Rule 4.
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_is_every_agents_that_has_its_template() {
        let registration = |owner: Value| serde_json::from_value::<Request>(json!({ "kind": "tool", "template": "77aa", "image": { "digest": "sha256:aa", "references": [] }, "owner": owner, "arguments": {} })).expect("a registration");
        assert_eq!(own(&registration(json!("template"))).as_deref(), Ok("77aa"));
        assert!(own(&registration(json!({ "agent": { "template": "9f2c", "index": 2 } }))).is_err());
    }
}
