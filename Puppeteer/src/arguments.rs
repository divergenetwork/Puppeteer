//! The arguments a tool of this image is made with: the `arguments` of
//! its template.

use serde::{Deserialize, Serialize};

// Every member is stated here and nowhere else: `--schema` prints this
// type's JSON Schema, which is the `schema` of the image's
// `.diverge/DIVERGE.md`, and `/register` reads the arguments as this
// type. An unknown member is refused.

/// The arguments a tool of this image is made with: none. An agent
/// declares the tool with `{}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arguments {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_are_none() {
        assert!(serde_json::from_str::<Arguments>("{}").is_ok());
        assert!(serde_json::from_str::<Arguments>(r#"{"anything":1}"#).is_err());
    }
}
