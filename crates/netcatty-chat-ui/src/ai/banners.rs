//! Pre-composer status/warning banners ported 1:1 from
//! `components/AIChatPanelContent.tsx:540-571` (`06a-049`).

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreComposerBannerKind {
    None,
    SteerWarning(String),
    ModelCatalogWarning(String),
    ModelCatalogLoading,
}

/// Pure precedence resolver matching `AIChatPanelContent.tsx:540-571`:
/// `steerWarning` > `modelCatalogWarning && !dismissed` > `modelCatalogLoading`.
pub fn select_pre_composer_banner(
    steer_warning: Option<&str>,
    model_catalog_warning: Option<&str>,
    model_catalog_warning_dismissed: bool,
    model_catalog_loading: bool,
) -> PreComposerBannerKind {
    if let Some(msg) = steer_warning.map(str::trim).filter(|s| !s.is_empty()) {
        return PreComposerBannerKind::SteerWarning(msg.to_owned());
    }
    if !model_catalog_warning_dismissed {
        if let Some(msg) = model_catalog_warning
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return PreComposerBannerKind::ModelCatalogWarning(msg.to_owned());
        }
    }
    if model_catalog_loading {
        return PreComposerBannerKind::ModelCatalogLoading;
    }
    PreComposerBannerKind::None
}

pub struct AiPreComposerBannerProps {
    pub steer_warning: Option<SharedString>,
    pub model_catalog_warning: Option<SharedString>,
    pub model_catalog_warning_dismissed: bool,
    pub model_catalog_loading: bool,
    pub labels: netcatty_ui::i18n::Messages,
    pub on_model_catalog_retry: Option<ClickHandler>,
    pub on_model_catalog_dismiss: Option<ClickHandler>,
}

/// Render the active pre-composer banner (`steerWarning`, `modelCatalogWarning` with
/// Retry/Dismiss controls, or `modelCatalogLoading`).
pub fn ai_pre_composer_banner(
    props: AiPreComposerBannerProps,
    tokens: &UiTokens,
) -> Option<AnyElement> {
    let t = *tokens;
    let amber_border = gpui_kit::rgb(0xf59e0b).opacity(0.25);
    let amber_bg = gpui_kit::rgb(0xf59e0b).opacity(0.10);
    let amber_text = gpui_kit::rgb(if t.is_dark { 0xfbbf24 } else { 0xd97706 });
    let amber_hover_text = gpui_kit::rgb(if t.is_dark { 0xfcd34d } else { 0xf59e0b });

    match select_pre_composer_banner(
        props.steer_warning.as_deref(),
        props.model_catalog_warning.as_deref(),
        props.model_catalog_warning_dismissed,
        props.model_catalog_loading,
    ) {
        PreComposerBannerKind::None => None,
        PreComposerBannerKind::SteerWarning(msg) => Some(
            div()
                .id("ai-steer-warning")
                .debug_selector(|| "ai-steer-warning".into())
                .role(Role::Status)
                .mx(px(12.0))
                .mb(px(6.0))
                .px(px(10.0))
                .py(px(6.0))
                .flex_shrink_0()
                .rounded(px(6.0))
                .border_1()
                .border_color(amber_border)
                .bg(amber_bg)
                .text_size(px(11.0))
                .line_height(px(16.0))
                .text_color(amber_text)
                .child(msg)
                .into_any_element(),
        ),
        PreComposerBannerKind::ModelCatalogWarning(msg) => {
            let retry_btn = props.on_model_catalog_retry.map(|cb| {
                div()
                    .id("ai-model-catalog-retry")
                    .debug_selector(|| "ai-model-catalog-retry".into())
                    .role(Role::Button)
                    .focusable()
                    .tab_index(0)
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(amber_text)
                    .cursor_pointer()
                    .hover(move |s| s.bg(amber_bg).text_color(amber_hover_text))
                    .on_click(move |ev, w, cx| cb(ev, w, cx))
                    .child(props.labels.text("ai.chat.modelCatalogRetry"))
            });
            let dismiss_btn = props.on_model_catalog_dismiss.map(|cb| {
                let close_label = props.labels.text("common.close");
                div()
                    .id("ai-model-catalog-dismiss")
                    .debug_selector(|| "ai-model-catalog-dismiss".into())
                    .role(Role::Button)
                    .aria_label(close_label)
                    .focusable()
                    .tab_index(0)
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .p(px(2.0))
                    .text_color(amber_text.opacity(0.70))
                    .cursor_pointer()
                    .hover(move |s| s.bg(amber_bg).text_color(amber_hover_text))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(close_label).build(w, cx)
                    })
                    .on_click(move |ev, w, cx| cb(ev, w, cx))
                    .child(Icon::new(IconName::X).size(px(14.0)))
            });
            Some(
                div()
                    .id("ai-model-catalog-warning")
                    .debug_selector(|| "ai-model-catalog-warning".into())
                    .role(Role::Status)
                    .mx(px(12.0))
                    .mb(px(6.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .flex_shrink_0()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(amber_border)
                    .bg(amber_bg)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(amber_text)
                    .child(div().min_w_0().flex_1().child(msg))
                    .children(retry_btn)
                    .children(dismiss_btn)
                    .into_any_element(),
            )
        }
        PreComposerBannerKind::ModelCatalogLoading => Some(
            div()
                .id("ai-model-catalog-loading")
                .debug_selector(|| "ai-model-catalog-loading".into())
                .role(Role::Status)
                .mx(px(12.0))
                .mb(px(6.0))
                .px(px(10.0))
                .py(px(6.0))
                .flex_shrink_0()
                .rounded(px(6.0))
                .bg(t.muted.alpha(0.40))
                .text_size(px(11.0))
                .line_height(px(16.0))
                .text_color(t.muted_foreground.alpha(0.70))
                .child(props.labels.text("ai.chat.loadingModels"))
                .into_any_element(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn pre_composer_banner_precedence_matches_electron() {
        assert_eq!(
            select_pre_composer_banner(Some("Steer failed"), Some("Catalog failed"), false, true),
            PreComposerBannerKind::SteerWarning("Steer failed".into())
        );
        assert_eq!(
            select_pre_composer_banner(None, Some("Catalog failed"), false, true),
            PreComposerBannerKind::ModelCatalogWarning("Catalog failed".into())
        );
        assert_eq!(
            select_pre_composer_banner(None, Some("Catalog failed"), true, true),
            PreComposerBannerKind::ModelCatalogLoading
        );
        assert_eq!(
            select_pre_composer_banner(None, Some("Catalog failed"), true, false),
            PreComposerBannerKind::None
        );
        assert_eq!(
            select_pre_composer_banner(Some("  "), Some(""), false, false),
            PreComposerBannerKind::None
        );
    }
}
