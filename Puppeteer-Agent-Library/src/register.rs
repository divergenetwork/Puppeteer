//! `POST /register`: the registration, once; the tools the puppet
//! depends on; and the one thing it asks of the daemon.

use std::sync::OnceLock;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use diverge_sdk::container_proxy::inside::register::request::Request;
use diverge_sdk::container_proxy::inside::register::response::Response;
use diverge_sdk::daemon::reference::{Dependency, Owner};
use diverge_sdk::shared::canonical;
use diverge_sdk::shared::containers::dependencies::Template;
use diverge_sdk::shared::permission::{Grant, dependency_tools};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::arguments::Arguments;
use crate::state::Shared;
use crate::stream;

/// The Puppeteer tool the puppet belongs to, as the daemon names it,
/// once the puppet is registered.
static PUPPETEER: OnceLock<Dependency> = OnceLock::new();

/// The Puppeteer tool the puppet belongs to, once it is registered.
pub fn puppeteer() -> Option<&'static Dependency> {
    PUPPETEER.get()
}

/// A dependency template's id, as the daemon names the tool made from
/// it: the SHA-256, in lowercase hex, of the template's canonical
/// bytes, with its image's references left out.
pub fn id_of(template: &Template) -> String {
    // A template that was read from JSON always serializes.
    let bytes = canonical::bytes(&template.hashed()).unwrap_or_default();
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the registration answers, for these arguments. The rules:
///
/// 1. **The Puppeteer tool is declared first**, then every other
///    dependency, in order. One that is the Puppeteer tool again is
///    left out.
/// 2. **One grant: the Puppeteer tool's API**, of that one tool and no
///    other, named by its template's id. The tool is shared by every
///    agent that declares it, so it is owned by its template.
pub fn answer(arguments: &Arguments) -> Response {
    let id = id_of(&arguments.puppeteer);
    // Rule 1.
    let mut dependencies = vec![arguments.puppeteer.clone()];
    dependencies.extend(arguments.dependencies.iter().filter(|dependency| id_of(dependency) != id).cloned());
    // Rule 2.
    let puppeteer = dependency_tools::Key { template: id, owner: dependency_tools::Owner::Template };
    let permissions = vec![Grant::DependencyTools(dependency_tools::Permission::Over { actions: vec![dependency_tools::Over::Api], within: dependency_tools::Within::Tools(vec![puppeteer]) })];
    Response { dependencies, permissions }
}

/// `POST /register`. The rules:
///
/// 1. Arguments that are not [`Arguments`] are `400`, with why: this
///    is the only check of them there is, and what it says is what a
///    person reads as the puppet's start error.
/// 2. A second registration is `409`, whatever it carries.
/// 3. Otherwise `200`, with [`answer`].
/// 4. Nothing is asked of the proxy before the answer: the proxy holds
///    every ask until the registration is answered, so a program that
///    waited for one would wait on itself. The stream to the tool is
///    begun on a task of its own, and is dialled once the answer has
///    gone.
pub async fn register(State(state): State<Shared>, Json(request): Json<Request>) -> Result<(StatusCode, Json<Response>), (StatusCode, Json<Value>)> {
    // Rule 1.
    let arguments = serde_json::from_value::<Arguments>(request.arguments).map_err(|error| (StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": error.to_string() }))))?;
    // Rule 2.
    if PUPPETEER.set(Dependency { template: id_of(&arguments.puppeteer), owner: Owner::Template }).is_err() {
        return Err((StatusCode::CONFLICT, Json(json!({ "kind": "registered", "error": "already registered, and it never changes" }))));
    }
    // Rule 4.
    tokio::spawn(stream::keep(state));
    // Rule 3.
    Ok((StatusCode::OK, Json(answer(&arguments))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dependency template of the image `digest`.
    fn template(digest: &str) -> Value {
        json!({ "image": { "digest": digest, "references": [{ "registry": "registry.diverge.network", "name": "diverge/puppeteer" }] }, "extra_memory": 0, "extra_disk": 0, "arguments": {} })
    }

    #[test]
    fn the_registration_declares_the_tool_and_asks_for_its_api() {
        let arguments: Arguments = serde_json::from_value(json!({ "puppeteer": template("sha256:aa"), "dependencies": [template("sha256:bb"), template("sha256:aa")] })).expect("arguments");
        let answered = answer(&arguments);
        // The tool first, then the other, and the tool not twice.
        assert_eq!(answered.dependencies.iter().map(|dependency| dependency.image.digest.as_str()).collect::<Vec<_>>(), ["sha256:aa", "sha256:bb"]);
        // The one grant, over the one tool.
        let id = id_of(&arguments.puppeteer);
        assert_eq!(id.len(), 64);
        assert_eq!(serde_json::to_value(&answered.permissions).expect("JSON"), json!([{ "dependency_tools": { "actions": ["api"], "within": { "tools": [{ "template": id, "owner": "template" }] } } }]));
        // Where the bytes are fetched from is no part of what the tool is.
        let mut elsewhere = arguments.puppeteer.clone();
        elsewhere.image.references.clear();
        assert_eq!(id_of(&elsewhere), id);
    }

    #[test]
    fn the_arguments_are_read() {
        let arguments: Arguments = serde_json::from_value(json!({ "puppeteer": template("sha256:aa") })).expect("no dependencies");
        assert!(arguments.dependencies.is_empty());
        assert!(serde_json::from_value::<Arguments>(json!({})).is_err());
        assert!(serde_json::from_value::<Arguments>(json!({ "puppeteer": template("sha256:aa"), "puppeter": 1 })).is_err());
    }
}
