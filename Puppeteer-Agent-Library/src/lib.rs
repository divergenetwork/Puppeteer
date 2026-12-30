//! A puppet: a Diverge agent that does nothing of its own. Everything
//! it says, and every tool it calls, is one the Puppeteer tool told it
//! to.
//!
//! This is the whole of both puppets, the eager one and the lazy one.
//! Each of the two is a crate of its own that is its [`Mode`], its
//! name and its image, and calls [`run`].
//!
//! The program is an HTTP server on the container's loopback, at the
//! port [`diverge_sdk::container_proxy::inside::port()`] names, and
//! the proxy the provider puts beside it is its only caller:
//!
//! | path | what it is | where |
//! |---|---|---|
//! | `POST /register` | the registration, once | [`register`] |
//! | `POST /run` | one run, as a stream of chunks | [`run`](mod@run) |
//! | `POST /enqueue` | messages for the run in progress | [`run`](mod@run) |
//!
//! `--schema`, the program's one argument, prints the JSON Schema of
//! the arguments it takes, which is the `schema` of each image's
//! `.diverge/DIVERGE.md`.
//!
//! What the puppet is handed, it tells the tool; what the tool tells
//! it, it does. The two speak the [`protocol`], over the [`stream`]
//! the puppet opens on the tool's API.

mod arguments;
mod civilization;
mod mcp;
pub mod protocol;
mod register;
mod run;
mod runs;
mod state;
mod stream;

use std::io::Write as _;
use std::sync::Arc;

use diverge_sdk::shared::containers::info::Document;

pub use crate::arguments::Arguments;
pub use crate::protocol::Mode;
use crate::state::State;

/// The program of the puppet of `mode`, whose image is named `name`:
/// the server, or, on `--schema`, the schema.
pub fn run(mode: Mode, name: &str) {
    let mut arguments = std::env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (None, None) => {}
        (Some(argument), None) if argument == "--schema" => return schema(),
        _ => {
            let _ = writeln!(std::io::stderr(), "usage: {name} [--schema]");
            std::process::exit(2);
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("the runtime could not be built");
    runtime.block_on(serve(mode));
}

/// `--schema`: the JSON Schema of the arguments on stdout.
fn schema() {
    let text = serde_json::to_string_pretty(&schemars::schema_for!(Arguments)).expect("the schema is JSON");
    if let Err(error) = writeln!(std::io::stdout(), "{text}") {
        let _ = writeln!(std::io::stderr(), "{error}");
        std::process::exit(1);
    }
}

/// The server, for the container's life, bound on the loopback: the
/// proxy is the only thing that dials it, and it is beside it.
async fn serve(mode: Mode) {
    let app = axum::Router::new()
        .route("/register", axum::routing::post(register::register))
        .route("/run", axum::routing::post(run::run))
        .route("/enqueue", axum::routing::post(run::enqueue))
        // No limit here: the civilization's own, 64 MiB for each message, is
        // the only one, and the proxy joins those that wait into one
        // request.
        .layer(axum::extract::DefaultBodyLimit::disable())
        .with_state(Arc::new(State::new(mode)));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", diverge_sdk::container_proxy::inside::port())).await.expect("the port could not be bound");
    axum::serve(listener, app).await.expect("the server stopped unexpectedly");
}

/// Hold an image's `.diverge/DIVERGE.md` to the program: it is one
/// Diverge accepts, an agent's, named `name`, of `mode`, and its
/// `schema` is what `--schema` prints. Each puppet's test calls it,
/// and it panics at what differs.
pub fn agrees(document: &str, name: &str, mode: Mode) {
    let document = Document::parse(document, false).expect("the document is valid");
    let document = serde_json::to_value(&document).expect("the document is JSON");
    assert_eq!(document["type"], "agent");
    assert_eq!(document["name"], name);
    assert_eq!(document["mode"], serde_json::to_value(mode).expect("the mode is JSON"));
    assert_eq!(document["schema"], serde_json::to_value(schemars::schema_for!(Arguments)).expect("the schema is JSON"));
}

#[cfg(test)]
mod tests {
    use diverge_sdk::provider::endpoints::containers::agents::run::server::response::AgenticLoopChunk;

    /// A chunk of text, as the tool would have the puppet say it.
    pub fn said(text: &str) -> AgenticLoopChunk {
        serde_json::from_value(serde_json::json!({ "type": "assistant_text_content", "text": text })).expect("a chunk")
    }
}
