//! The arguments a puppet is made with: the `arguments` of its
//! template. The Puppeteer tool writes both, when it makes the
//! template; no agent states them.

use diverge_sdk::shared::containers::dependencies::Template;
use serde::{Deserialize, Serialize};

// Every member is stated here and nowhere else: `--schema` prints this
// type's JSON Schema, which is the `schema` of each image's
// `.diverge/DIVERGE.md`, and `/register` reads the arguments as this
// type. An unknown member is refused.
//
// The doc comments here are the schema's descriptions.

/// The arguments a puppet is made with. The Puppeteer tool writes
/// them when it makes the puppet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// The Puppeteer tool this puppet belongs to, as a dependency
    /// template: its image, what it gets and what it is made with.
    /// The puppet declares it as a dependency, connects to its API,
    /// and does what it is told there and nothing else.
    pub puppeteer: Template,
    /// The other tools the puppet depends on: each a tool image, with
    /// what a tool of it gets and is made with. The daemon deploys
    /// them for the puppet when it starts, and serves them to it
    /// beside the tools attached to it. Absent, none.
    #[serde(default)]
    pub dependencies: Vec<Template>,
}
