//! `POST /register`: the registration, once.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use diverge_sdk::civilization::reference::{Owner, Tool};
use diverge_sdk::container_proxy::inside::register::request::Request;
use serde_json::{Value, json};

use crate::arguments::Arguments;
use crate::state::Shared;
use crate::stream;

/// The Puppeteer tool the arguments name, as a request names it. It is
/// shared by every agent that has it, so it is nobody's in particular.
fn puppeteer(arguments: Arguments) -> Tool {
    Tool { template: arguments.puppeteer, owner: Owner::Template }
}

/// `POST /register`. The rules:
///
/// 1. Arguments that are not [`Arguments`] are `400`, with why: this
///    is the only check of them there is, and what it says is what a
///    person reads as the puppet's start error.
/// 2. A second registration is `409`, whatever it carries.
/// 3. Otherwise `204`.
/// 4. Nothing is asked of the proxy before the answer: the proxy holds
///    every ask until the registration is answered, so a program that
///    waited for one would wait on itself. The stream to the tool is
///    begun on a task of its own, and is dialled once the answer has
///    gone.
pub async fn register(State(state): State<Shared>, Json(request): Json<Request>) -> Result<StatusCode, (StatusCode, Json<Value>)> {
    // Rule 1.
    let arguments = serde_json::from_value::<Arguments>(request.arguments).map_err(|error| (StatusCode::BAD_REQUEST, Json(json!({ "kind": "arguments", "error": error.to_string() }))))?;
    // Rule 2.
    if state.puppeteer.set(puppeteer(arguments)).is_err() {
        return Err((StatusCode::CONFLICT, Json(json!({ "kind": "registered", "error": "already registered, and it never changes" }))));
    }
    // Rule 4.
    tokio::spawn(stream::keep(state));
    // Rule 3.
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_name_the_tool_by_its_templates_id() {
        let read = |arguments| serde_json::from_value::<Arguments>(arguments);
        let named = puppeteer(read(json!({ "puppeteer": "ab" })).expect("arguments"));
        assert_eq!(serde_json::to_value(named).expect("JSON"), json!({ "template": "ab", "owner": "template" }));
        // It is required, is an id and not a template, and is all there is.
        for refused in [json!({}), json!({ "puppeteer": { "image": {} } }), json!({ "puppeteer": "ab", "tools": [] })] {
            assert!(read(refused.clone()).is_err(), "{refused}");
        }
    }
}
