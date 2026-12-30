//! `POST /authorizer`: what this tool's puppets may ask of the
//! civilization.
//!
//! Every puppet's template names this tool as its authorizer, so the
//! civilization puts each request a puppet makes to it. A puppet needs
//! one request and makes no other: the one that opens its stream to this
//! tool. So that is all that is authorized, and it is held to every part
//! of it. The rules:
//!
//! 1. **The caller is a puppet this tool made**: see
//!    [`Store::knows`](crate::store::Store::knows). The civilization states
//!    who is asking, and no caller can state another.
//! 2. **The request is `tools/api`, of this very tool.**
//! 3. **It is `GET` of the path a puppet opens its stream at**, and of
//!    nothing else.
//! 4. **It is not relayed**: this tool is on this civilization.
//! 5. **Anything else is refused**, with why: a puppet's request that is
//!    another, and every request of anything that is no puppet of this
//!    tool's but names it its authorizer.
//! 6. **Where the database does not answer, there is no answer**: `500`,
//!    which the civilization tells the puppet as an authorizer that could
//!    not decide, so the puppet asks again.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use diverge_sdk::civilization::creator::Creator;
use diverge_sdk::civilization::endpoints::tools::api::client::request::Frame;
use diverge_sdk::civilization::reference::{Owner, Tool};
use diverge_sdk::shared::containers::authorizer::request::Request;
use diverge_sdk::shared::containers::authorizer::response::Answer;
use puppeteer_agent_library::protocol::PATH;
use serde_json::{Value, json};

use crate::state::Shared;

/// The one request there is to authorize, as the civilization names it.
const API: &str = "tools/api";

/// What anything refused is told.
const REFUSED: &str = "a Puppeteer authorizes its own puppets to open their stream to it, and nothing else";

/// Rules 2 to 4: whether the request at `path` is the one that opens a
/// stream to the tool whose template is `own`.
fn opens(path: &str, request: Value, own: &str) -> bool {
    let Ok(request) = serde_json::from_value::<Frame>(request) else {
        return false;
    };
    path == API && request.relay.is_none() && request.tool == Tool { template: own.to_string(), owner: Owner::Template } && request.head.method == "GET" && request.head.path == PATH
}

/// `POST /authorizer`: the module's rules.
pub async fn authorize(State(state): State<Shared>, Json(asked): Json<Request>) -> Result<Json<Answer>, (StatusCode, Json<Value>)> {
    let refused = || Ok(Json(Answer { authorized: false, message: Some(REFUSED.to_string()) }));
    let (Creator::Agent(agent), Some(own)) = (asked.caller, state.own.get()) else {
        return refused();
    };
    if !opens(&asked.path, asked.request, own) {
        return refused();
    }
    match state.store.knows(&state.client, &agent.template, agent.index, agent.name.as_deref()).await {
        Ok(true) => Ok(Json(Answer { authorized: true, message: None })),
        Ok(false) => refused(),
        // Rule 6.
        Err(why) => Err((StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "kind": "database", "error": why })))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The request a puppet makes, with `changed` written over it.
    fn request(changed: Value) -> Value {
        let mut request = json!({ "justification": "why", "tool": { "template": "own", "owner": "template" }, "method": "GET", "path": "/api/puppet", "headers": [["upgrade", "websocket"]] });
        request.as_object_mut().expect("an object").extend(changed.as_object().expect("an object").clone());
        request
    }

    #[test]
    fn only_the_opening_of_a_stream_to_this_tool_is_authorized() {
        assert!(opens(API, request(json!({})), "own"));
        // Another request, whatever its body.
        for path in ["tools/frontend", "agents/message", "tools/api/", "TOOLS/API", ""] {
            assert!(!opens(path, request(json!({})), "own"), "{path}");
        }
        for (wrong, changed) in [
            ("another tool", json!({ "tool": { "template": "other", "owner": "template" } })),
            ("an agent's tool of the same template", json!({ "tool": { "template": "own", "owner": { "agent": { "template": "t", "index": 0 } } } })),
            ("another method", json!({ "method": "POST" })),
            ("the method in another case", json!({ "method": "get" })),
            ("another path", json!({ "path": "/api" })),
            ("a longer path", json!({ "path": "/api/puppet/x" })),
            ("a query", json!({ "path": "/api/puppet?x=1" })),
            ("a relay", json!({ "relay": ["4fQz"] })),
            ("a relay of nothing", json!({ "relay": [] })),
        ] {
            assert!(!opens(API, request(changed), "own"), "{wrong}");
        }
        assert!(!opens(API, json!(null), "own"));
        assert!(!opens(API, json!({}), "own"));
    }

    #[test]
    fn whoever_is_no_agent_is_refused_and_nothing_is_looked_up() {
        tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime").block_on(async {
            let state = Shared::default();
            state.own.set("own".to_string()).expect("registered");
            let asked = |caller: Value| Json(serde_json::from_value::<Request>(json!({ "caller": caller, "path": API, "request": request(json!({})) })).expect("a question"));
            for caller in [json!({ "type": "client", "identity": { "issuer": "i", "subject": "s" } }), json!({ "type": "tool", "template": "own", "owner": "template" })] {
                let Json(answer) = authorize(State(state.clone()), asked(caller)).await.expect("an answer");
                assert_eq!((answer.authorized, answer.message.as_deref()), (false, Some(REFUSED)));
            }
        });
    }
}
