//! Desktop options shared by the group editor, draft initialization and submission.
use super::group_protocols::Protocol;
use super::*;
use netcatty_domain::models::GroupConfig;
use serde_json::Value;

#[derive(Clone, Copy)]
enum Kind {
    Choice(&'static [&'static str]),
    Flag,
    Dimension,
    Level,
    Text,
}
#[derive(Clone, Copy)]
struct OptionField {
    key: &'static str,
    wire: &'static str,
    label: &'static str,
    default: &'static str,
    kind: Kind,
}
macro_rules! option {
    ($protocol:literal,$wire:literal,$label:literal,$default:literal,$kind:expr) => {
        OptionField {
            key: concat!("group-aside.", $protocol, ".", $wire),
            wire: $wire,
            label: concat!("hostDetails.", $protocol, ".", $label),
            default: $default,
            kind: $kind,
        }
    };
}
const RDP: &[OptionField] = &[
    option!(
        "rdp",
        "resolutionMode",
        "resolutionMode",
        "dynamic",
        Kind::Choice(&["dynamic", "fit", "fixed"])
    ),
    option!("rdp", "width", "width", "1920", Kind::Dimension),
    option!("rdp", "height", "height", "1080", Kind::Dimension),
    option!(
        "rdp",
        "colorDepth",
        "colorDepth",
        "32",
        Kind::Choice(&["32", "24", "16"])
    ),
    option!("rdp", "audioEnabled", "audio", "true", Kind::Flag),
    option!("rdp", "clipboardSync", "clipboard", "true", Kind::Flag),
    option!(
        "rdp",
        "clipboardFilesEnabled",
        "clipboardFiles",
        "true",
        Kind::Flag
    ),
    option!(
        "rdp",
        "securityMode",
        "securityMode",
        "auto",
        Kind::Choice(&["auto", "nla", "tls", "rdp"])
    ),
    option!(
        "rdp",
        "ignoreCertErrors",
        "ignoreCertErrors",
        "false",
        Kind::Flag
    ),
    option!("rdp", "loadBalanceInfo", "loadBalanceInfo", "", Kind::Text),
    option!("rdp", "alternateShell", "alternateShell", "", Kind::Text),
    option!("rdp", "shellWorkingDir", "shellWorkingDir", "", Kind::Text),
];
const VNC: &[OptionField] = &[
    option!(
        "vnc",
        "scalingMode",
        "scalingMode",
        "fit",
        Kind::Choice(&["fit", "actual", "stretch", "dynamic"])
    ),
    option!("vnc", "quality", "quality", "6", Kind::Level),
    option!("vnc", "compressionLevel", "compression", "2", Kind::Level),
    option!("vnc", "viewOnly", "viewOnly", "false", Kind::Flag),
    option!("vnc", "sharedSession", "sharedSession", "true", Kind::Flag),
    option!("vnc", "clipboardSync", "clipboard", "true", Kind::Flag),
    option!(
        "vnc",
        "showRemoteCursor",
        "showRemoteCursor",
        "true",
        Kind::Flag
    ),
];
fn schema(p: Protocol) -> &'static [OptionField] {
    match p {
        Protocol::Rdp => RDP,
        Protocol::Vnc => VNC,
        _ => &[],
    }
}
fn json(g: &GroupConfig, p: Protocol) -> Value {
    match p {
        Protocol::Rdp => serde_json::to_value(&g.rdp_config),
        Protocol::Vnc => serde_json::to_value(&g.vnc_config),
        _ => Ok(Value::Null),
    }
    .expect("serializable desktop options")
}
fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}
pub(super) fn refresh_placeholders(group: &GroupConfig, w: &mut Window, cx: &mut App) {
    let parent = json(group, Protocol::Rdp);
    let m = netcatty_ui::i18n::Messages::current(cx);
    for field in RDP {
        let fallback = match field.wire {
            "loadBalanceInfo" => m.text("hostDetails.rdp.loadBalanceInfoPlaceholder"),
            "alternateShell" => m.text("hostDetails.rdp.alternateShellPlaceholder"),
            "shellWorkingDir" => m.text("hostDetails.rdp.shellWorkingDirPlaceholder"),
            _ if matches!(field.kind, Kind::Dimension) => field.default,
            _ => continue,
        };
        let inherited = text(&parent[field.wire]);
        let hint = if inherited.is_empty() { fallback.to_owned() } else { inherited };
        if let Some(input) = UiInputRegistry::input(w.window_handle().window_id(), field.key, cx) {
            input.update(cx, |i, cx| i.set_placeholder(hint, w, cx));
        }
    }
}

pub(crate) fn values(g: &GroupConfig) -> Vec<(&'static str, String)> {
    let mut out = vec![];
    for tab in [Protocol::Rdp, Protocol::Vnc] {
        let config = json(g, tab);
        out.extend(schema(tab).iter().map(|f| (f.key, text(&config[f.wire]))));
    }
    out
}
pub(super) fn reset(p: Protocol, w: &mut Window, cx: &mut App) {
    for f in schema(p) {
        UiInputRegistry::set_value(f.key, "", w, cx);
    }
}
pub(crate) fn apply(input_owner: gpui_kit::WindowId,
    g: &mut GroupConfig,
    old: &GroupConfig,
    tab: Protocol,
    cx: &App,
) -> Result<(), String> {
    let original = json(old, tab);
    let mut value = json(g, tab);
    if value.is_null() {
        return Ok(());
    }
    for f in schema(tab) {
        let v = UiInputRegistry::value(input_owner, f.key, cx);
        if v == text(&original[f.wire]) {
            continue;
        }
        if v.trim().is_empty() {
            value.as_object_mut().unwrap().remove(f.wire);
            continue;
        }
        value[f.wire] = match f.kind {
            Kind::Flag => (v == "true").into(),
            Kind::Text => v.trim().into(),
            Kind::Dimension => v
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|n| (200..=8192).contains(n))
                .ok_or("Enter a desktop dimension between 200 and 8192")?
                .into(),
            Kind::Level => v
                .parse::<u8>()
                .ok()
                .filter(|n| *n <= 9)
                .ok_or("Enter a level between 0 and 9")?
                .into(),
            Kind::Choice(c) if c.contains(&v.as_str()) => {
                if f.wire == "colorDepth" {
                    v.parse::<u8>().unwrap().into()
                } else {
                    v.into()
                }
            }
            _ => return Err("Choose a valid desktop setting".into()),
        };
    }
    match tab {
        Protocol::Rdp => g.rdp_config = serde_json::from_value(value).map_err(|e| e.to_string())?,
        Protocol::Vnc => g.vnc_config = serde_json::from_value(value).map_err(|e| e.to_string())?,
        _ => {}
    }
    Ok(())
}
pub(super) fn render(input_owner: gpui_kit::WindowId,
    tab: Protocol,
    ui: &UiTokens,
    draft: &HostAsideInteractiveState,
    cx: &App,
) -> AnyElement {
    let m = netcatty_ui::i18n::Messages::current(cx);
    let inherited = json(&draft.group_protocols.inherited, tab);
    let effective = |f: &OptionField| {
        let local = UiInputRegistry::value(input_owner, f.key, cx);
        if !local.is_empty() {
            return local;
        }
        let parent = text(&inherited[f.wire]);
        if parent.is_empty() {
            f.default.into()
        } else {
            parent
        }
    };
    let mut card = NcSectionCard::new(m.text("hostDetails.remoteDesktop.sectionTitle"), ui)
        .icon(IconName::Monitor);
    for f in schema(tab) {
        if matches!(f.kind, Kind::Dimension) && effective(&RDP[0]) != "fixed" {
            continue;
        }
        if f.wire == "clipboardFilesEnabled" && effective(&RDP[5]) != "true" {
            continue;
        }
        if f.wire == "loadBalanceInfo" {
            card = card.child(
                NcButton::new("group-rdp-advanced", ui)
                    .variant(NcButtonVariant::Ghost)
                    .label(m.text("hostDetails.rdp.advanced"))
                    .on_click(move |_, _, cx| {
                        HostAsideInteractiveState::update(input_owner, cx, |s| {
                            s.group_protocols.advanced = !s.group_protocols.advanced
                        })
                    }),
            );
        }
        if matches!(f.kind, Kind::Text) && !draft.group_protocols.advanced {
            continue;
        }
        let v = effective(f);
        let key = f.key;
        let change = move |s: &str, w: &mut Window, cx: &mut App| {
            UiInputRegistry::set_value(key, s, w, cx);
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |_| {});
        };
        let control = match f.kind {
            Kind::Flag => NcSwitch::new(key, v == "true", ui)
                .on_change(move |b, w, cx| change(if b { "true" } else { "false" }, w, cx))
                .into_any_element(),
            Kind::Dimension | Kind::Text => {
                NcRegisteredInput::new(key, "", SharedString::from(v), ui)
                    .size(NcInputSize::Sm)
                    .into_any_element()
            }
            Kind::Level => {
                netcatty_ui::controls::NcSlider::new(key, v.parse().unwrap_or_default(), 0., 9., ui)
                    .step(1.)
                    .on_change(move |n, w, cx| change(&n.round().to_string(), w, cx))
                    .into_any_element()
            }
            Kind::Choice(options) => {
                let label = |v: &str| {
                    if f.wire == "colorDepth" {
                        format!("{v}-bit")
                    } else {
                        m.lookup(&format!("{}.{v}", f.label))
                            .unwrap_or(v)
                            .to_string()
                    }
                };
                let choices = std::iter::once((String::new(), label(&v)))
                    .chain(options.iter().map(|o| (o.to_string(), label(o))))
                    .collect();
                group_choice_field(input_owner,
                    ui,
                    draft,
                    AsideOpenMenu::GroupSshOption(key),
                    key,
                    m.text(f.label),
                    choices,
                    cx,
                )
                .into_any_element()
            }
        };
        let hint = if matches!(f.kind, Kind::Flag) {
            m.lookup(&format!("{}Desc", f.label))
        } else {
            None
        };
        card = card.child(help_setting_row(ui, m.text(f.label), hint, control));
    }
    card.into_any_element()
}
