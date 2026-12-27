//! Reusable Netcatty AI & Shimmer UI primitives mapped 1:1 from official Netcatty JSX/CSS:
//! - `ai_shimmer_text` (`index.css .thinking-shimmer` -> `gpui_kit::component::shimmer::ShimmerText`, 1500ms)
//! - `ai_streaming_dots` (`ChatMessageList.tsx:1056-1062` -> 3×6px staggered bounce animation)
//! - `ai_panel_header` (`AIChatPanelContent.tsx:288-374` -> strict 32px single-row header)
//! - `ai_user_bubble` (`messageShell.tsx` -> right-aligned `max-w-[95%] rounded-lg`, zero avatar/header)
//! - `ai_markdown_reply` (`messageResponse.tsx` -> `TextView::markdown().stream_fade().selectable(true)`, zero card box)
//! - `ai_thinking_block` (`ThinkingBlock.tsx` -> borderless toggle + shimmer + 144px top-fade body)
//! - `ai_tool_call_card` & `ai_tool_call_group` (`tool-call.tsx`, `ToolCallGroup.tsx` -> 3 equal-width approval buttons)
//! - `ai_activity_group` & `ai_token_usage_pill` (`AgentActivityGroup.tsx`)
//! - `ai_composer_shell` (`ChatInput.tsx`, `prompt-input.tsx`, `input-group.tsx`, `ComposerThinkingChip.tsx`)
//! - `ai_recent_empty_state` & `ai_session_history_drawer` (`AIChatPanelContent.tsx`, `AIChatSessionHistoryDrawer.tsx`)

use std::cell::Cell;
use std::f32::consts::PI;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
#[path="ai_context_ring.rs"]
mod context_ring;
#[path="ai_history_action.rs"]
mod history_action;
#[path="ai_markdown.rs"]
mod markdown;
#[path="ai_tool_artifacts.rs"]
pub mod tool_artifacts;
use gpui_kit::component::shimmer::{ShimmerStyle, ShimmerText};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::base::{Easing, TextView, TextViewMotion, TextViewStyle};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use netcatty_ui::tokens::{MONO_FONT_FAMILY, RADIUS_FULL, RADIUS_LG, RADIUS_MD, RADIUS_XL, UiTokens, tabular_numbers};


#[path = "ai_image_dimensions.rs"]
mod image_dimensions;
pub use image_dimensions::AiImageDimensions;


#[path = "ai_activity.rs"]
mod activity;
pub use activity::{ai_activity_group, has_visible_activities, visible_activity_count};
pub use netcatty_domain::agent_activity::{AgentActivity as AiActivityItem, AgentUsage as AiTokenUsage};

// ---------------------------------------------------------------------------
// 9. Composer Shell (`ChatInput.tsx`, `prompt-input.tsx`, `input-group.tsx`)
// ---------------------------------------------------------------------------


mod helpers;
mod banners;
mod header_and_bubbles;
mod tool_approval_helpers;
mod tool_cards;
mod tool_group;
mod composer;
mod history_drawer;
mod interactive_cards;

pub use helpers::*;
pub use banners::*;
pub use header_and_bubbles::*;
pub use tool_approval_helpers::*;
pub use tool_cards::*;
pub use tool_group::*;
pub use composer::*;
pub use history_drawer::*;
pub use interactive_cards::*;
#[allow(unused_imports)]
use self::{
    banners::*, composer::*, header_and_bubbles::*, helpers::*, history_drawer::*,
    interactive_cards::*, tool_approval_helpers::*, tool_cards::*, tool_group::*,
};

#[cfg(test)]
#[path = "ai/ai_tests.rs"]
mod ai_tests;
