//! What the program shares.

use std::sync::Arc;

use diverge_sdk::civilization::reference::Tool;
use diverge_sdk::container_proxy::inside::Client;
use tokio::sync::SetOnce;

use crate::civilization::Civilization;
use crate::protocol::Mode;
use crate::runs::Runs;

/// The container's own: which puppet it is, its client of the proxy
/// beside it, its connection to the civilization, and the run in progress.
pub struct State {
    /// Eager or lazy.
    pub mode: Mode,
    /// The Puppeteer tool the puppet belongs to, once it is registered.
    pub puppeteer: SetOnce<Tool>,
    /// The proxy, as one client: the tools the puppet is served, the
    /// civilization, and a run of the puppet's own.
    pub client: Client,
    /// The connection to the civilization, kept.
    pub civilization: Civilization,
    /// The run in progress, and what is said of it to the tool.
    pub runs: Runs,
}

impl State {
    /// The state a puppet of `mode` starts with.
    pub fn new(mode: Mode) -> Self {
        State { mode, puppeteer: SetOnce::new(), client: Client::default(), civilization: Civilization::default(), runs: Runs::default() }
    }
}

/// The state, shared.
pub type Shared = Arc<State>;
