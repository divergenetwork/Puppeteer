//! The arguments a tool of this image is made with: the `arguments` of
//! its template.

use diverge_sdk::shared::permission::Tags;
use diverge_sdk::shared::permission::tools_templates::{Listed, Within};
use serde::{Deserialize, Serialize};

// Every member is stated here and nowhere else: `--schema` prints this
// type's JSON Schema, which is the `schema` of the image's
// `.diverge/DIVERGE.md`, and `/register` reads the arguments as this
// type. An unknown member is refused.
//
// The doc comments here are the schema's descriptions.

/// Which tools this Puppeteer may give its puppets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// The tool templates this Puppeteer may put on a puppet, and take
    /// off one: `"none"`, `"any"`, the ones listed, as
    /// `{"ids": ["<tool template id>"]}`, or the ones tagged, as
    /// `{"all_tags": ["…"]}` or `{"any_tags": ["…"]}`. Required:
    /// nothing is allowed by leaving it out.
    pub tools: Allowed,
}

/// How far over tool templates a Puppeteer reaches: none of them, all
/// of them, the ones listed, or the ones the tags let through.
//
// It is the civilization's own reach over tool templates, with two changes.
// `none` is a word here, since a grant that reaches nothing is simply
// not asked for. And `attached` is not: in a tool's hands it reaches
// nothing, so it would say `none` under another name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Allowed {
    /// `"none"` or `"any"`.
    Word(Word),
    /// Exactly the tool templates listed, each by its id.
    Listed(Listed),
    /// The tool templates that carry every one of `all_tags` and any
    /// one of `any_tags`.
    Tagged(Tags),
}

/// One of the two words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Word {
    /// No tool template: a puppet is given no tool.
    None,
    /// Every tool template there is.
    Any,
}

impl Allowed {
    /// Why this is refused, where it is. Tags that name no tag are: the
    /// civilization reads them as every tool template there is, and nothing
    /// is ever allowed by what was left out. `"any"` says that.
    pub fn refused(&self) -> Option<&'static str> {
        match self {
            Allowed::Tagged(tags) if tags.all_tags.is_empty() && tags.any_tags.is_empty() => Some("`tools` names no tag, which would be every tool template: say `\"any\"` for that, or `\"none\"` for none"),
            _ => None,
        }
    }

    /// The civilization's reach this is, or `None` where it reaches nothing
    /// and no grant is asked for.
    pub fn within(&self) -> Option<Within> {
        match self {
            Allowed::Word(Word::None) => None,
            Allowed::Word(Word::Any) => Some(Within::Any),
            Allowed::Listed(listed) => Some(Within::Listed(listed.clone())),
            Allowed::Tagged(tags) => Some(Within::Only(tags.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_one_argument_is_required_and_says_how_far() {
        let read = |arguments| serde_json::from_value::<Arguments>(arguments).map(|arguments| arguments.tools.within());
        assert_eq!(read(json!({ "tools": "none" })).expect("none"), None);
        assert_eq!(read(json!({ "tools": "any" })).expect("any"), Some(Within::Any));
        assert_eq!(read(json!({ "tools": { "ids": ["ab"] } })).expect("a list"), Some(Within::Listed(Listed { ids: vec!["ab".to_string()] })));
        assert_eq!(read(json!({ "tools": { "all_tags": ["safe"] } })).expect("tags"), Some(Within::Only(Tags { all_tags: vec!["safe".to_string()], any_tags: Vec::new() })));
        // Nothing is allowed by omission, a word that is neither is refused, and so is the civilization's `attached`, which reaches nothing here.
        for refused in [json!({}), json!({ "tools": "all" }), json!({ "tools": "attached" }), json!({ "tools": "any", "anything": 1 })] {
            assert!(read(refused.clone()).is_err(), "{refused}");
        }
        // Tags that name no tag would be every tool template, and are refused; a list of none is none, and is not.
        let allowed = |tools| serde_json::from_value::<Arguments>(json!({ "tools": tools })).expect("arguments").tools;
        for empty in [json!({}), json!({ "all_tags": [] }), json!({ "all_tags": [], "any_tags": [] })] {
            assert!(allowed(empty.clone()).refused().is_some(), "{empty}");
        }
        for taken in [json!("none"), json!("any"), json!({ "ids": [] }), json!({ "any_tags": ["safe"] })] {
            assert!(allowed(taken.clone()).refused().is_none(), "{taken}");
        }
    }
}
