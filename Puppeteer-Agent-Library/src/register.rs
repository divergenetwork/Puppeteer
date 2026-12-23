//! `POST /register`: the registration, once; the one tool the puppet
//! declares; and the one thing it asks of the civilization.

use std::sync::OnceLock;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use diverge_sdk::container_proxy::inside::register::request::Request;
use diverge_sdk::container_proxy::inside::register::response::Response;
use diverge_sdk::civilization::reference::{Owner, Tool};
use diverge_sdk::shared::canonical;
use diverge_sdk::shared::containers::dependencies::Template;
use diverge_sdk::shared::permission::{Grant, tools};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::arguments::Arguments;
use crate::state::Shared;
use crate::stream;

/// The Puppeteer tool the puppet belongs to, as the civilization names it,
/// once the puppet is registered.
static PUPPETEER: OnceLock<Tool> = OnceLock::new();

/// The Puppeteer tool the puppet belongs to, once it is registered.
pub fn puppeteer() -> Option<&'static Tool> {
    PUPPETEER.get()
}

/// A tool template's id, as the civilization names the tool made from
/// it: the SHA-256, in lowercase hex, of the template's canonical
/// bytes, with its image's references left out.
pub fn id_of(template: &Template) -> String {
    // A template that was read from JSON always serializes.
    let bytes = canonical::bytes(&template.hashed()).unwrap_or_default();
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the registration answers, for these arguments. The rules:
///
/// 1. **The Puppeteer tool is declared, and nothing else.** Every
///    other tool the puppet has is one its record lists, which the
///    Puppeteer tool puts there.
/// 2. **One grant: the Puppeteer tool's API**, of that one tool and no
///    other, named by its template's id. The tool is shared by every
///    agent that has it, so it is nobody's in particular.
pub fn answer(arguments: &Arguments) -> Response {
    // Rule 1.
    let dependencies = vec![arguments.puppeteer.clone()];
    // Rule 2.
    let puppeteer = tools::Key { template: id_of(&arguments.puppeteer), owner: tools::Owner::Template };
    let permissions = vec![Grant::Tools(tools::Permission::Over { actions: vec![tools::Over::Api], within: tools::Within::Tools(vec![puppeteer]) })];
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
    if PUPPETEER.set(Tool { template: id_of(&arguments.puppeteer), owner: Owner::Template }).is_err() {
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

    /// A tool template of the image `digest`.
    fn template(digest: &str) -> Value {
        json!({ "image": { "digest": digest, "references": [{ "registry": "registry.diverge.network", "name": "diverge/puppeteer" }] }, "extra_memory": 0, "extra_disk": 0, "arguments": {} })
    }

    #[test]
    fn the_registration_declares_the_tool_and_asks_for_its_api() {
        let arguments: Arguments = serde_json::from_value(json!({ "puppeteer": template("sha256:aa") })).expect("arguments");
        let answered = answer(&arguments);
        // The tool, and nothing else.
        assert_eq!(answered.dependencies.iter().map(|declared| declared.image.digest.as_str()).collect::<Vec<_>>(), ["sha256:aa"]);
        // The one grant, over the one tool.
        let id = id_of(&arguments.puppeteer);
        assert_eq!(id.len(), 64);
        assert_eq!(serde_json::to_value(&answered.permissions).expect("JSON"), json!([{ "tools": { "actions": ["api"], "within": { "tools": [{ "template": id, "owner": "template" }] } } }]));
        // Where the bytes are fetched from is no part of what the tool is.
        let mut elsewhere = arguments.puppeteer.clone();
        elsewhere.image.references.clear();
        assert_eq!(id_of(&elsewhere), id);
    }

    #[test]
    fn the_arguments_are_read() {
        assert!(serde_json::from_value::<Arguments>(json!({ "puppeteer": template("sha256:aa") })).is_ok());
        assert!(serde_json::from_value::<Arguments>(json!({})).is_err());
        // A puppet takes no tools as arguments: the ones it has are on its record.
        assert!(serde_json::from_value::<Arguments>(json!({ "puppeteer": template("sha256:aa"), "dependencies": [] })).is_err());
        assert!(serde_json::from_value::<Arguments>(json!({ "puppeteer": template("sha256:aa"), "puppeter": 1 })).is_err());
    }
}
