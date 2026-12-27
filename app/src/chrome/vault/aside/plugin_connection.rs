use super::*;
use crate::chrome::i18n::Messages;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use netcatty_domain::{
    models::{Host, PluginConnectionConfig},
    plugin_connection,
};
use netcatty_transport::plugin_host::HostProvider;
use netcatty_ui::controls::{NcCombobox, NcComboboxOption};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq)]
enum Picker {
    Provider,
    Auth,
    Credential,
}
impl Picker {
    const ALL: [Self; 3] = [Self::Provider, Self::Auth, Self::Credential];
    fn id(self) -> &'static str {
        match self {
            Self::Provider => "host-plugin-provider",
            Self::Auth => "host-plugin-auth",
            Self::Credential => "host-plugin-credential",
        }
    }
    fn placeholder(self) -> &'static str {
        match self {
            Self::Provider => "hostDetails.plugin.provider.placeholder",
            Self::Auth => "hostDetails.plugin.authentication.placeholder",
            Self::Credential => "hostDetails.plugin.credential.placeholder",
        }
    }
}

pub(crate) struct PluginDraft {
    pub active: bool,
    pub watch: Option<Task<()>>,
    providers: Vec<HostProvider>,
    credentials: Vec<NcComboboxOption>,
    pub provider_cleared: bool,
    protocol: String,
    config: Option<PluginConnectionConfig>,
    pub field: Entity<TextareaState>,
    pickers: [Entity<InputState>; 3],
    selected_labels: [String; 3],
    open: Option<Picker>,
    highlighted: isize,
    editor_height: f32,
    resize_origin: (f32, f32),
}

impl PluginDraft {
    pub fn open(
        host: &Host,
        discover: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let protocol = host
            .protocol
            .as_ref()
            .map(|p| p.as_str())
            .unwrap_or_default()
            .to_owned();
        let provider_cleared = protocol == "plugin:";
        let active = plugin_connection::provider_id(host.protocol.as_ref()).is_some();
        if !active && !provider_cleared && !discover {
            return None;
        }
        let config = if active {
            host.plugin_connection.clone()
        } else {
            None
        };
        let value = config
            .as_ref()
            .map(|s| &s.configuration)
            .cloned()
            .unwrap_or_else(|| json!({}));
        let field = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(true)
                .default_value(serde_json::to_string_pretty(&value).unwrap())
        });
        let messages = Messages::current(cx);
        let selected_labels = [
            config
                .as_ref()
                .map(|c| c.provider_id.clone())
                .unwrap_or_else(|| {
                    protocol
                        .strip_prefix("plugin:")
                        .unwrap_or_default()
                        .to_owned()
                }),
            config
                .as_ref()
                .and_then(|c| c.authentication_provider_id.clone())
                .unwrap_or_else(|| {
                    messages
                        .text("hostDetails.plugin.authentication.none")
                        .to_owned()
                }),
            messages
                .text(
                    if config
                        .as_ref()
                        .and_then(|c| c.credential_id.as_ref())
                        .is_some()
                    {
                        "hostDetails.plugin.credential.unavailable"
                    } else {
                        "hostDetails.plugin.credential.none"
                    },
                )
                .to_owned(),
        ];
        let pickers = Picker::ALL.map(|p| {
            cx.new(|cx| {
                let mut input =
                    InputState::new(window, cx).placeholder(messages.text(p.placeholder()));
                input.set_value(selected_labels[p as usize].clone(), window, cx);
                input
            })
        });
        Some(cx.new(|cx| {
            cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.refresh_windows();
                }
            })
            .detach();
            for p in Picker::ALL {
                cx.subscribe(
                    &pickers[p as usize],
                    move |draft: &mut Self, field, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change)
                            && field.read(cx).value().as_str() != draft.selected_labels[p as usize]
                        {
                            draft.open = Some(p);
                            draft.highlighted = -1;
                            cx.refresh_windows();
                        }
                    },
                )
                .detach();
            }
            Self {
                pickers,
                selected_labels,
                open: None,
                highlighted: -1,
                editor_height: 128.,
                resize_origin: (0., 128.),
                watch: None,
                providers: vec![],
                credentials: vec![],
                active,
                provider_cleared,
                protocol,
                config,
                field,
            }
        }))
    }

    pub fn visible(&self) -> bool {
        self.active || self.providers.iter().any(|row| row.kind == "connection")
    }
    pub fn catalog(
        &mut self,
        providers: Vec<HostProvider>,
        credentials: Vec<NcComboboxOption>,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.providers = providers;
        self.credentials = credentials;
        self.sync_labels(w, cx);
        cx.refresh_windows();
    }

    fn selected(&self, p: Picker) -> &str {
        let config = self.config.as_ref();
        match p {
            Picker::Provider => config
                .map(|c| c.provider_id.as_str())
                .or_else(|| self.protocol.strip_prefix("plugin:")),
            Picker::Auth => config.and_then(|c| c.authentication_provider_id.as_deref()),
            Picker::Credential => config.and_then(|c| c.credential_id.as_deref()),
        }
        .unwrap_or_default()
    }
    fn provider(&self) -> Option<&HostProvider> {
        self.providers.iter().find(|row| {
            row.kind == "connection" && row.provider_id == self.selected(Picker::Provider)
        })
    }
    fn options(&self, p: Picker, cx: &App) -> Vec<NcComboboxOption> {
        let m = Messages::current(cx);
        let mut options = match p {
            Picker::Provider => Vec::new(),
            Picker::Auth => vec![NcComboboxOption::new(
                "",
                m.text("hostDetails.plugin.authentication.none"),
            )],
            Picker::Credential => {
                let mut rows = vec![NcComboboxOption::new(
                    "",
                    m.text("hostDetails.plugin.credential.none"),
                )];
                rows.extend(self.credentials.iter().cloned());
                let id = self.selected(p);
                if !id.is_empty() && !rows.iter().any(|row| row.value.as_ref() == id) {
                    rows.push(
                        NcComboboxOption::new(
                            id.to_owned(),
                            m.text("hostDetails.plugin.credential.unavailable"),
                        )
                        .sublabel(id.to_owned()),
                    );
                }
                return rows;
            }
        };
        let kind = if p == Picker::Provider {
            "connection"
        } else {
            "authentication"
        };
        options.extend(
            self.providers
                .iter()
                .filter(|item| item.kind == kind)
                .map(|item| NcComboboxOption::new(item.provider_id.clone(), item.title.clone())),
        );
        options
    }
    fn sync_labels(&mut self, w: &mut Window, cx: &mut App) {
        for p in Picker::ALL {
            let id = self.selected(p);
            let label = self
                .options(p, cx)
                .iter()
                .find(|item| item.value.as_ref() == id)
                .map(|item| item.label.to_string())
                .unwrap_or_else(|| id.to_owned());
            self.selected_labels[p as usize] = label.clone();
            let input = &self.pickers[p as usize];
            if self.open != Some(p) && input.read(cx).value().as_str() != label {
                input.update(cx, |i, cx| i.set_value(label, w, cx));
            }
        }
    }

    pub fn checked(&self, cx: &App) -> Result<PluginConnectionConfig, &'static str> {
        let invalid = "hostDetails.plugin.configuration.invalid";
        let mut config = self.config.clone().ok_or(invalid)?;
        config.configuration =
            serde_json::from_str::<Value>(&self.field.read(cx).value()).map_err(|_| invalid)?;
        let config = plugin_connection::sanitize(&self.protocol, config).ok_or(invalid)?;
        if self
            .provider()
            .and_then(|row| row.configuration_schema.as_ref())
            .is_some_and(|schema| {
                !plugin_connection::configuration_matches_schema(schema, &config.configuration)
            })
        {
            return Err("hostDetails.plugin.configuration.schemaInvalid");
        }
        Ok(config)
    }
}

fn choose(draft: &Entity<PluginDraft>, p: Picker, value: &str, w: &mut Window, cx: &mut App) {
    draft.update(cx, |d, cx| {
        if !value.is_empty()
            && !d
                .options(p, cx)
                .iter()
                .any(|opt| opt.value.as_ref() == value)
        {
            return;
        }
        let id = (!value.is_empty()).then(|| value.to_owned());
        match p {
            Picker::Provider => {
                d.active = id.is_some();
                d.provider_cleared = !d.active;
                d.protocol = format!("plugin:{value}");
                d.config = id.map(|provider_id| PluginConnectionConfig {
                    provider_id,
                    configuration: json!({}),
                    authentication_provider_id: None,
                    credential_id: None,
                    extras: Default::default(),
                });
                d.field.update(cx, |s, cx| s.set_value("{}", w, cx));
            }
            Picker::Auth => {
                if let Some(c) = d.config.as_mut() {
                    c.authentication_provider_id = id
                }
            }
            Picker::Credential => {
                if let Some(c) = d.config.as_mut() {
                    c.credential_id = id
                }
            }
        }
        d.open = None;
        d.highlighted = -1;
        d.sync_labels(w, cx);
        cx.refresh_windows();
    });
}

fn picker(draft: &Entity<PluginDraft>, p: Picker, ui: &UiTokens, cx: &App) -> NcCombobox {
    let m = Messages::current(cx);
    let d = draft.read(cx);
    let selected = d.selected(p);
    let options = d.options(p, cx);
    let field = &d.pickers[p as usize];
    let text = field.read(cx).value().to_string();
    let toggle = draft.clone();
    let active = draft.clone();
    let save = draft.clone();
    let clear = draft.clone();
    NcCombobox::new(p.id(), field, options, ui)
        .open(d.open == Some(p))
        .selected(selected.to_owned())
        .input_text(text.clone())
        .searching(text != d.selected_labels[p as usize])
        .active_index(d.highlighted)
        .empty_text(m.text(if p == Picker::Provider {
            "hostDetails.plugin.provider.empty"
        } else {
            "common.noResultsFound"
        }))
        .on_open_change(move |open, w, cx| {
            toggle.update(cx, |d, cx| {
                if let Some(prev) = d.open {
                    d.pickers[prev as usize].update(cx, |i, cx| {
                        i.set_value(d.selected_labels[prev as usize].clone(), w, cx)
                    });
                }
                d.open = open.then_some(p);
                d.highlighted = -1;
                cx.refresh_windows();
            })
        })
        .on_active_change(move |idx, _, cx| {
            active.update(cx, |d, cx| {
                d.highlighted = idx;
                cx.refresh_windows();
            })
        })
        .on_select(move |v, w, cx| choose(&save, p, v.as_ref(), w, cx))
        .on_clear(move |_, w, cx| choose(&clear, p, "", w, cx))
}

struct ResizeConfig(Entity<PluginDraft>);

fn resize_handle(draft: &Entity<PluginDraft>, color: Hsla) -> impl IntoElement {
    let press = draft.clone();
    let drag = draft.clone();
    div()
        .id("host-plugin-json-resize")
        .debug_selector(|| "host-plugin-json-resize".into())
        .absolute()
        .right(px(0.))
        .bottom(px(0.))
        .size(px(14.))
        .cursor_row_resize()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, _| {
                    for offset in [4., 7.] {
                        let mut path = PathBuilder::stroke(px(1.));
                        path.move_to(point(
                            bounds.right() - px(2. + offset),
                            bounds.bottom() - px(2.),
                        ));
                        path.line_to(point(
                            bounds.right() - px(2.),
                            bounds.bottom() - px(2. + offset),
                        ));
                        if let Ok(path) = path.build() {
                            w.paint_path(path, color);
                        }
                    }
                },
            )
            .size_full(),
        )
        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
            press.update(cx, |state, _| {
                state.resize_origin = (event.position.y.as_f32(), state.editor_height)
            })
        })
        .on_drag(ResizeConfig(draft.clone()), |_, _, _, cx| {
            cx.new(|_| EmptyView)
        })
        .on_drag_move(move |event: &DragMoveEvent<ResizeConfig>, _, cx| {
            if event.drag(cx).0 == drag {
                drag.update(cx, |state, cx| {
                    let (start, height) = state.resize_origin;
                    state.editor_height =
                        (height + event.event.position.y.as_f32() - start).max(128.);
                    cx.refresh_windows();
                });
            }
        })
}
pub(super) fn render(draft: &Entity<PluginDraft>, ui: &UiTokens, cx: &App) -> AnyElement {
    let msg = Messages::current(cx);
    let state = draft.read(cx);
    let reset = draft.clone();
    let error = state.checked(cx).err();
    let field = state.field.clone();
    let label = msg.text("hostDetails.plugin.configuration.label");
    div()
        .id("host-plugin-section")
        .debug_selector(|| "host-plugin-section".into())
        .child(
            NcSectionCard::new(msg.text("hostDetails.plugin.title"), ui)
                .icon(IconName::Plug)
                .when(state.active && state.provider().is_none(), |card| {
                    card.help_text(msg.text("hostDetails.plugin.unavailable"))
                })
                .child(picker(draft, Picker::Provider, ui, cx))
                .when(state.active, |card| {
                    card.child(picker(draft, Picker::Auth, ui, cx))
                        .child(picker(draft, Picker::Credential, ui, cx))
                        .child(
                            div()
                                .id("host-plugin-json")
                                .debug_selector(|| "host-plugin-json".into())
                                .w_full()
                                .relative()
                                .h(px(state.editor_height))
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(ui.border)
                                .bg(ui.background)
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(px(12.))
                                .child(
                                    Textarea::new(&field)
                                        .aria_label(label)
                                        .appearance(false)
                                        .bordered(false)
                                        .h(px(state.editor_height - 18.)),
                                )
                                .child(resize_handle(draft, ui.muted_foreground)),
                        )
                        .when_some(error, |el, msg_key| {
                            el.child(
                                div()
                                    .id("host-plugin-json-error")
                                    .debug_selector(|| "host-plugin-json-error".into())
                                    .text_size(px(12.))
                                    .text_color(ui.destructive)
                                    .child(msg.text(msg_key)),
                            )
                        })
                        .child(
                            NcButton::new("host-plugin-reset", ui)
                                .variant(NcButtonVariant::Outline)
                                .size(NcButtonSize::Sm)
                                .icon(IconName::RotateCcw)
                                .label(msg.text("hostDetails.plugin.useSsh"))
                                .on_click(move |_, w, cx| {
                                    reset.update(cx, |d, cx| {
                                        d.active = false;
                                        d.provider_cleared = false;
                                        d.config = None;
                                        d.protocol = "ssh".to_owned();
                                        d.open = None;
                                        d.field.update(cx, |s, cx| s.set_value("{}", w, cx));
                                        d.sync_labels(w, cx);
                                        cx.refresh_windows();
                                    })
                                }),
                        )
                }),
        )
        .into_any_element()
}
