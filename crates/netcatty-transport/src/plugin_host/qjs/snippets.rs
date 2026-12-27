//! Validate the same public parameters as the Electron vault bridge. The
//! application owns the snippet library and never exposes its raw records.
use super::{json, Json};
use crate::plugin_host::package::validator;
use std::sync::LazyLock;

/// Electron's control-message budget. A list can contain 1,000 snippets.
pub const SNIPPETS_REPLY_LIMIT: usize = 8 << 20;

static LIST: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("SnippetListParams"));
static GET: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("SnippetGetParams"));
static SAVE: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("SnippetSaveParams"));
static DELETE: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("SnippetDeleteParams"));

pub(super) fn validate(method: &str, args: &mut Json) -> bool {
    let Some(values) = args.as_array_mut() else {
        return false;
    };
    // Each SDK operation takes just one parameter. Never forward unrelated arguments.
    values.truncate(1);
    let schema = match method {
        "snippets.list" => {
            if values.first().is_none_or(Json::is_null) {
                *args = json!([{}]);
            }
            &LIST
        }
        "snippets.get" => &GET,
        "snippets.save" => &SAVE,
        "snippets.delete" => &DELETE,
        _ => return false,
    };
    schema.is_valid(&args[0])
}

#[cfg(test)]
mod tests;
