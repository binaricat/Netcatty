//! Official Netcatty Card & Section primitives:
//! - `NcCard` (`components/ui/card.tsx`): `rounded(RADIUS_LG) border bg(card)` + `card_shadow`
//! - `NcSectionCard` (`components/HostDetailsSection.tsx` 1:1): `rounded(RADIUS_XL) border(border/60) bg(card) p(14px) gap(10px)`
//! - `NcSettingRow` (HostDetails flat `h=40px` row & Settings `py=12px` title+desc+control row)
//! - `NcSettingCard` (`components/settings/settings-ui.tsx`): `rounded(RADIUS_LG) border bg(card) px(16px)` with `1px` dividers
//! - `NcSoftCard` (`index.css .soft-card`): `rounded(RADIUS_XL) bg(card) border(border/80)` + `soft_card_shadow`

mod help;

use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::tokens::{RADIUS_LG, RADIUS_XL, UiTokens};

/// Standard shadcn card (`components/ui/card.tsx`).
#[derive(IntoElement)]
pub struct NcCard {
    tokens: UiTokens,
    padding_px: f32,
    gap_px: f32,
    children: Vec<AnyElement>,
}

impl NcCard {
    pub fn new(tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            padding_px: 16.0,
            gap_px: 12.0,
            children: Vec::new(),
        }
    }

    pub fn p(mut self, padding_px: f32) -> Self {
        self.padding_px = padding_px;
        self
    }

    pub fn gap(mut self, gap_px: f32) -> Self {
        self.gap_px = gap_px;
        self
    }
}

impl ParentElement for NcCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for NcCard {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        div()
            .w_full()
            .p(px(self.padding_px))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(t.border)
            .bg(t.card)
            .text_color(t.card_foreground)
            .shadow(t.card_shadow())
            .flex()
            .flex_col()
            .gap(px(self.gap_px))
            .children(self.children)
    }
}

/// Official `HostDetailsSection.tsx` card:
/// `p-3.5 (14px) space-y-2.5 (10px) bg-card border border-border/60 shadow-none rounded-xl (12px)`
/// with header: 16px muted icon + `12px font-semibold text-foreground` + optional help icon + right action slot.
#[derive(IntoElement)]
pub struct NcSectionCard {
    tokens: UiTokens,
    title: SharedString,
    icon: Option<IconName>,
    help_text: Option<SharedString>,
    header_action: Option<AnyElement>,
    children: Vec<AnyElement>,
}

impl NcSectionCard {
    pub fn new(title: impl Into<SharedString>, tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            title: title.into(),
            icon: None,
            help_text: None,
            header_action: None,
            children: Vec::new(),
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn help_text(mut self, help: impl Into<SharedString>) -> Self {
        self.help_text = Some(help.into());
        self
    }

    pub fn header_action(mut self, action: impl IntoElement) -> Self {
        self.header_action = Some(action.into_any_element());
        self
    }
}

impl ParentElement for NcSectionCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// A semibold title optically centered beside an icon.
#[derive(IntoElement)]
pub struct NcIconTitle {
    pub title: SharedString,
    pub font_size: Pixels,
    pub container: Div,
}

impl RenderOnce for NcIconTitle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let title_size = self.font_size;
        let mut font = window.text_style().font();
        font.weight = FontWeight::SEMIBOLD;
        let text = cx.text_system();
        let id = text.resolve_font(&font);
        // GPUI centers the ascent/descent box. Some faces (e.g. Helvetica) put
        // the cap center a full pixel above it. Leave subpixel differences alone.
        let baseline = (text.ascent(id, title_size) - text.descent(id, title_size).abs()) / 2.;
        let high_title = text.cap_height(id, title_size) / 2. - baseline >= px(1.);
        // Classify descenders at one size so this result can be shared across
        // title sizes. Ignore the small overshoot of round letters.
        let lower_title = high_title && *window
            .use_keyed_state((self.title.clone(), id.0), cx, |_, cx| {
                !self.title.chars().any(|ch| {
                    cx.text_system().typographic_bounds(id, px(12.), ch)
                        .is_ok_and(|bounds| bounds.origin.y <= px(-1.))
                })
            })
            .read(cx);
        self.container
            .when(lower_title, |title| title.relative().top(px(1.)))
            .text_size(title_size)
            .font_weight(font.weight)
            .child(self.title)
    }
}

impl RenderOnce for NcSectionCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.tokens;
        div()
            .w_full()
            .p(px(14.0))
            .rounded(px(RADIUS_XL))
            .border_1()
            .border_color(t.border.alpha(0.6))
            .bg(t.card)
            .text_color(t.card_foreground)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .min_h(px(20.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .when_some(self.icon, |this, icon| {
                        this.child(div().w(px(16.)).h(px(20.)).flex_shrink_0()
                            .flex().items_center().justify_center()
                            .child(Icon::new(icon).size(px(16.)).text_color(t.muted_foreground)))
                    })
                    .child(NcIconTitle {
                        title: self.title.clone(),
                        font_size: px(12.0),
                        container: div().line_height(px(20.0)).text_color(t.foreground),
                    })
                    .when_some(self.help_text.filter(|text| !text.is_empty()), |this, text| {
                        this.child(help::Help { label: self.title, text, tokens: t, row_left: None })
                    })
                    .when_some(self.header_action, |this, action| {
                        this.child(div().ml_auto().flex_shrink_0().child(action))
                    }),
            )
            .children(self.children)
    }
}

/// Shared host form label and fixed-size control slot (HostDetailsSettingRow).
pub fn host_setting_row(
    ui: &UiTokens,
    label: SharedString,
    leading: Option<IconName>,
    hint: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    div().w_full().h(px(40.)).flex_shrink_0().px(px(4.))
        .flex().items_center().justify_between().gap(px(12.))
        .child(div().flex_1().min_w_0().flex().items_center().gap(px(8.))
            .when_some(leading, |el, icon| el.child(div().size(px(16.)).flex_shrink_0().flex().items_center().justify_center()
                .child(Icon::new(icon).size(px(14.)).text_color(ui.muted_foreground))))
            .child(div().min_w_0().truncate().text_size(px(14.)).line_height(px(20.))
                .debug_selector({let name = label.clone(); move || format!("host-setting-label-{name}")})
                .font_weight(FontWeight::MEDIUM).text_color(ui.foreground).child(label.clone()))
            .when_some(hint.filter(|text| !text.is_empty()), |el, text| {
                let left = std::rc::Rc::new(std::cell::Cell::default());
                let measure = left.clone();
                el.on_prepaint(move |bounds, _, _| measure.set(bounds.left()))
                    .child(help::Help { label, text, tokens: *ui, row_left: Some(left) })
            }))
        .child(div().flex_shrink_0().child(control))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NcSettingRowDensity {
    /// Settings page row (`py-3 gap-4`, title + optional description + right control).
    #[default]
    Settings,
    /// HostDetails flat row (`h-10 px-1 gap-3`, compact single-line label + right control).
    HostDetails,
}

/// Official `SettingRow` (`settings-ui.tsx`) and `HostDetailsSettingRow`.
#[derive(IntoElement)]
pub struct NcSettingRow {
    tokens: UiTokens,
    title: SharedString,
    description: Option<SharedString>,
    status_id: Option<&'static str>,
    density: NcSettingRowDensity,
    control: Option<AnyElement>,
}

impl NcSettingRow {
    pub fn new(title: impl Into<SharedString>, tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            title: title.into(),
            description: None,
            status_id: None,
            density: NcSettingRowDensity::Settings,
            control: None,
        }
    }

    pub fn host_details(title: impl Into<SharedString>, tokens: &UiTokens) -> Self {
        Self::new(title, tokens).density(NcSettingRowDensity::HostDetails)
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn status_description(mut self, id: &'static str, desc: impl Into<SharedString>) -> Self {
        self.status_id = Some(id);
        self.description = Some(desc.into());
        self
    }
    pub fn density(mut self, density: NcSettingRowDensity) -> Self {
        self.density = density;
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for NcSettingRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        if self.density == NcSettingRowDensity::HostDetails {
            return host_setting_row(&t, self.title, None, None, div().children(self.control));
        }
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .py(px(12.)).gap(px(16.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(14.)).line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.foreground)
                            .child(self.title),
                    )
                    .when_some(self.description, |this, desc| {
                        let text=div().text_size(px(12.0)).line_height(px(16.)).text_color(t.muted_foreground);
                        if let Some(id)=self.status_id {
                            let selector=format!("{id}-{desc}");
                            this.child(text.id(id).role(Role::Status).debug_selector(move||selector.clone()).child(desc))
                        }else{
                            this.child(text.child(desc))
                        }
                    }),
            )
            .when_some(self.control, |this, control| {
                this.child(div().flex_shrink_0().child(control))
            })
    }
}

/// Official `SettingCard` (`components/settings/settings-ui.tsx`):
/// `rounded-lg (10.4px) border bg-card px-4` with automatic `1px` `tokens.border` dividers between rows.
#[derive(IntoElement)]
pub struct NcSettingCard {
    tokens: UiTokens,
    rows: Vec<AnyElement>,
}

impl NcSettingCard {
    pub fn new(tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            rows: Vec::new(),
        }
    }

    pub fn row(mut self, row: impl IntoElement) -> Self {
        self.rows.push(row.into_any_element());
        self
    }
}

impl ParentElement for NcSettingCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.rows.extend(elements);
    }
}

impl RenderOnce for NcSettingCard {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        let mut children: Vec<AnyElement> = Vec::with_capacity(self.rows.len().saturating_mul(2));
        for (idx, row) in self.rows.into_iter().enumerate() {
            if idx > 0 {
                children.push(div().w_full().h(px(1.0)).bg(t.border).into_any_element());
            }
            children.push(row);
        }

        div()
            .w_full()
            .px(px(16.0))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(t.border)
            .bg(t.card)
            .text_color(t.card_foreground)
            .flex()
            .flex_col()
            .children(children)
    }
}

/// Shared surface for grid items in Vault, including draggable host and group cards.
/// Official `.soft-card` (`index.css:650-654`): the border stays `border/80` in every state.
/// Hovering only lifts the card (`.elevate`, see `crate::hover::vault_grid_hover_lift`);
/// it does not recolor the border — measured in Electron 2006ae15.
pub fn vault_item_surface<E: Styled + InteractiveElement>(
    element: E,
    background: Hsla,
    border: Hsla,
    foreground: Hsla,
) -> E {
    element
        .rounded(px(RADIUS_XL))
        .border_1()
        .border_color(border.alpha(0.8))
        .bg(background)
        .shadow(vec![
            BoxShadow::new(px(0.), px(4.), foreground.alpha(0.06)).blur_radius(px(12.)),
        ])
}

/// Official `.soft-card` (`index.css`): `rounded-xl bg-card border-border/80` + soft shadow.
#[derive(IntoElement)]
pub struct NcSoftCard {
    tokens: UiTokens,
    vault_item: bool,
    padding_px: f32,
    gap_px: f32,
    grid_hover_lift: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl NcSoftCard {
    pub fn new(tokens: &UiTokens) -> Self {
        Self {
            tokens: *tokens,
            vault_item: false,
            padding_px: 14.0,
            gap_px: 10.0,
            grid_hover_lift: None,
            children: Vec::new(),
        }
    }

    /// Vault item sized by its content rather than a fixed-height grid slot.
    pub fn vault_item(tokens: &UiTokens) -> Self {
        Self {
            vault_item: true,
            ..Self::new(tokens)
        }
    }

    /// Official `.elevate` hover lift for grid cards (`index.css:693-699`). `key` must be
    /// unique per card; list rows must not set it.
    pub fn grid_hover_lift(mut self, key: impl Into<SharedString>) -> Self {
        self.grid_hover_lift = Some(key.into());
        self
    }

    pub fn p(mut self, padding_px: f32) -> Self {
        self.padding_px = padding_px;
        self
    }

    pub fn gap(mut self, gap_px: f32) -> Self {
        self.gap_px = gap_px;
        self
    }
}

impl ParentElement for NcSoftCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for NcSoftCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.tokens;
        if let Some(key) = self.grid_hover_lift {
            let card = vault_item_surface(div().id(key.clone()), t.card, t.border, t.foreground)
                .w_full()
                .p(px(self.padding_px))
                .when(!self.vault_item, |card| card.h_full().py(px(8.)).justify_center())
                .text_color(t.card_foreground)
                .flex()
                .flex_col()
                .gap(px(self.gap_px))
                .children(self.children);
            return crate::hover::vault_grid_hover_lift(key, card, window, cx).into_any_element();
        }
        let surface = if self.vault_item {
            vault_item_surface(div(), t.card, t.border, t.foreground)
        } else {
            div()
                .rounded(px(RADIUS_XL))
                .border_1()
                .border_color(t.border.alpha(0.8))
                .bg(t.card)
                .shadow(t.soft_card_shadow())
        };
        surface
            .w_full()
            .p(px(self.padding_px))
            .text_color(t.card_foreground)
            .flex()
            .flex_col()
            .gap(px(self.gap_px))
            .children(self.children)
            .into_any_element()
    }
}
