//! Puppeteer: the tool an agent makes puppets with, and controls them
//! through.
//!
//! A puppet is an agent with no model, of one of the two puppet
//! images, which does nothing of its own. This tool makes one for the
//! agent that asks, lists that agent's, and deletes them: see
//! [`tools`]. And it has a puppet make an MCP exchange, as itself,
//! with the tools that puppet is served: see [`commands`]. And it has
//! a puppet say something in the run it is in, see [`say`], ends that
//! run, and has an eager puppet begin one of its own: see [`runs`].
//! And it keeps what each puppet is handed, in a queue the agent reads,
//! see [`queue`] and [`read`], and tells the agent when one holds
//! something: see [`notices`].
//!
//! The program is an HTTP server on the container's loopback, at the
//! port [`diverge_sdk::container_proxy::inside::port()`] names, and
//! the proxy the provider puts beside it is its only caller:
//!
//! | path | what it is | where |
//! |---|---|---|
//! | `POST /register` | the registration, once | [`register`] |
//! | `POST /authorizer` | what this tool's puppets may do | [`authorizer`] |
//! | `/mcp` | the MCP server: the tools an agent calls | [`mcp`] |
//! | `GET /api/puppet` | the stream a puppet opens to this tool | [`link`] |
//!
//! `--schema`, the program's one argument, prints the JSON Schema of
//! the arguments it takes, which is the `schema` of the image's
//! `.diverge/DIVERGE.md`.
//!
//! Beside the server runs one clock, which sends the notices: see
//! [`notices`]. It runs while the container does: what it owes is in
//! the database, and it reads it at every start.
//!
//! # Nothing of the proxy's before it is needed
//!
//! The proxy may not be up until a request comes. So nothing here
//! touches it at registration: the database and the civilization are reached
//! on first use, and the clock reaches neither before the tool is
//! registered.

mod arguments;
mod authorizer;
mod caller;
mod commands;
mod civilization;
mod decision;
mod fault;
mod link;
mod mcp;
mod notices;
mod page;
mod puppet;
mod puppets;
mod queue;
mod read;
mod register;
mod runs;
mod say;
mod state;
mod store;
mod tools;

use std::io::Write as _;
use std::sync::Arc;

use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};

use crate::arguments::Arguments;
use crate::state::State;

/// The image's name, as its MCP server states it. The same as `name`
/// in `.diverge/DIVERGE.md`.
const NAME: &str = "puppeteer";

/// The program: the server, or, on `--schema`, the schema.
fn main() {
    let mut arguments = std::env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (None, None) => {}
        (Some(argument), None) if argument == "--schema" => return schema(),
        _ => {
            let _ = writeln!(std::io::stderr(), "usage: {NAME} [--schema]");
            std::process::exit(2);
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("the runtime could not be built");
    runtime.block_on(serve());
}

/// `--schema`: the JSON Schema of [`Arguments`] on stdout.
fn schema() {
    let text = serde_json::to_string_pretty(&schemars::schema_for!(Arguments)).expect("the schema is JSON");
    if let Err(error) = writeln!(std::io::stdout(), "{text}") {
        let _ = writeln!(std::io::stderr(), "{error}");
        std::process::exit(1);
    }
}

/// The server and the clock, for the container's life. The server is
/// bound on the loopback: the proxy is the only thing that dials it,
/// and it is beside it.
async fn serve() {
    let state = Arc::new(State::default());
    tokio::spawn(notices::run(state.clone()));
    // No MCP session ends for being idle, and none for being slow to
    // begin. rmcp's defaults end a session after five minutes in which
    // neither side sent anything, and one that is not initialized in
    // time. The only caller here is the proxy, which keeps one session
    // for as long as it needs it: a session ends when the proxy ends
    // it, or the container does.
    let mut sessions = LocalSessionManager::default();
    sessions.session_config.keep_alive = None;
    sessions.session_config.init_timeout = None;
    let served = state.clone();
    let mcp = StreamableHttpService::new(move || Ok(mcp::Server(served.clone())), Arc::new(sessions), StreamableHttpServerConfig::default().with_max_request_body_bytes(usize::MAX));
    // No limit on a request here or at the MCP server above: the
    // civilization's own, 64 MiB for each message, is the only one.
    let app = axum::Router::new()
        .route("/register", axum::routing::post(register::register))
        .route("/authorizer", axum::routing::post(authorizer::authorize))
        .layer(axum::extract::DefaultBodyLimit::disable())
        .with_state(state.clone())
        .nest_service("/mcp", mcp)
        .merge(link::routes(state));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", diverge_sdk::container_proxy::inside::port())).await.expect("the port could not be bound");
    axum::serve(listener, app).await.expect("the server stopped unexpectedly");
}

#[cfg(test)]
mod tests {
    use diverge_sdk::shared::containers::info::Document;

    use super::*;

    /// The image's `.diverge/DIVERGE.md` is one Diverge accepts, and
    /// says what the program says: its type, its name, and the schema
    /// of its arguments. A change to [`Arguments`] fails this until the
    /// document's `schema` is what `--schema` prints.
    #[test]
    fn the_document_agrees_with_the_program() {
        let document = Document::parse(include_str!("../.diverge/DIVERGE.md"), false).expect("the document is valid");
        let document = serde_json::to_value(&document).expect("the document is JSON");
        assert_eq!(document["type"], "tool");
        assert_eq!(document["name"], NAME);
        assert_eq!(document["authorizer"], true);
        assert_eq!(document["schema"], serde_json::to_value(schemars::schema_for!(Arguments)).expect("the schema is JSON"));
    }
}
