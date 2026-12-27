//! Tool artifact name normalization, CLI inference, MCP envelope unwrapping,
//! parsers, routing (`Plugin -> RemoteDesktop -> Terminal -> Vault -> ToolCall`),
//! and native GPUI artifact cards ported 1:1 from `components/ai/toolArtifacts/*`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::LazyLock;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use regex::Regex;
use serde_json::Value;

use netcatty_ui::tokens::{
    UiTokens, AMBER_400, AMBER_500, EMERALD_400, EMERALD_500, MONO_FONT_FAMILY, SKY_500,
    VIOLET_400, VIOLET_500,
};


#[path = "ai_tool_artifacts/cards.rs"]
mod cards;
#[path = "ai_tool_artifacts/parsing.rs"]
mod parsing;

pub use cards::*;
pub use parsing::*;
#[allow(unused_imports)]
use self::{cards::*, parsing::*};

#[cfg(test)]
#[path = "ai_tool_artifacts/ai_tool_artifacts_tests.rs"]
mod ai_tool_artifacts_tests;
