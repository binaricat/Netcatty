//! Global threshold changes through the original Monitor form. The only host
//! reads are the bundled synthetic fleet and the test adapter's write journal.
use super::super::context_menu::press;
use super::*;
use gpui_kit::{
    component::input::InputState, test::TestQueryExt, EntityInputHandler, Focusable, MouseButton,
};
use std::{cell::RefCell, rc::Rc};

pub(super) fn replay(
    app: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    view: &str,
    zh: bool,
    storage: &std::path::Path,
    click: impl Fn(&mut HeadlessAppContext, &str, &str),
    snapshot: impl Fn(&mut HeadlessAppContext, &str),
) {
    let (last, save, reset) = if zh {
        ("防抖连续触发次数", "保存阈值", "恢复默认")
    } else {
        (
            "Hysteresis (consecutive polls)",
            "Save Thresholds",
            "Reset Defaults",
        )
    };
    let read = |app: &mut HeadlessAppContext, expected: u8, writes: u8, stage: &str| {
        let end = Instant::now() + Duration::from_secs(6);
        loop {
            app.run_until_parked();
            let bytes = std::fs::read(storage).expect("fixture storage");
            let raw: Value = serde_json::from_slice(&bytes).unwrap();
            let observed = raw
                .get("rule-write")
                .map(|v| serde_json::from_str::<Value>(v.as_str().unwrap()).unwrap());
            if writes == 0 {
                assert!(observed.is_none(), "draft unexpectedly saved: {observed:?}");
                break;
            }
            if let Some(ref v) = observed {
                if v["count"] == writes {
                    assert_eq!(v["value"]["cpuWarning"], expected);
                    assert_eq!(v["value"]["cpuCritical"], 95);
                    eprintln!("rules stored {stage} {v}");
                    break;
                }
            }
            assert!(
                Instant::now() < end,
                "{stage}: expected {writes} writes, got {observed:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    app.update_window(window, |_, w, _| w.activate_window())
        .unwrap();
    for (stage, start, edit, action, expected, writes) in [
        ("discard", 80, Some("71"), None, 80, 0),
        ("save", 80, Some("73"), Some(save), 73, 1),
        ("clamp", 73, Some("5"), Some(save), 10, 2),
        ("reset", 10, None, Some(reset), 80, 3),
        ("restored", 80, None, None, 80, 3),
    ] {
        let fields = Rc::new(RefCell::new(Vec::new()));
        let watch = app.update(|cx| {
            let fields = fields.clone();
            cx.observe_new::<InputState>(move |_, _, cx| fields.borrow_mut().push(cx.weak_entity()))
        });
        click(app, "Alerts & Rules", "告警与阈值");
        settle(app, window, view, "text", last);
        drop(watch);
        let inputs = app.update(|cx| {
            let mut seen = fields
                .borrow()
                .iter()
                .filter_map(|f| f.upgrade())
                .filter(|i| i.read(cx).value().parse::<f64>().is_ok())
                .collect::<Vec<_>>();
            seen.sort_by_key(|i| {
                let c = i.read(cx).input_bounds().center();
                (f32::from(c.y).round() as i32, f32::from(c.x).round() as i32)
            });
            seen
        });
        assert_eq!(inputs.len(), 19);
        let value =
            |app: &mut HeadlessAppContext| app.update(|cx| inputs[0].read(cx).value().to_string());
        assert_eq!(value(app), start.to_string(), "{stage} readback");
        if let Some(text) = edit {
            let input = &inputs[0];
            let pos = app.update(|cx| input.read(cx).input_bounds().center());
            press(app, window, MouseButton::Left, pos.x.into(), pos.y.into());
            app.update_window(window, |_, w, cx| {
                assert!(Focusable::focus_handle(input.read(cx), cx).is_focused(w));
                input.update(cx, |state, cx| {
                    state.replace_text_in_range(Some(0..start.to_string().len()), text, w, cx)
                });
            })
            .unwrap();
            settle_together(app, window, view, "text", last, &[("value", text)]);
            assert_eq!(value(app), text);
        }
        if let Some(button) = action {
            let pos = app
                .update_window(window, |_, w, _| w.find_by_label(button).bounds().center())
                .unwrap();
            press(app, window, MouseButton::Left, pos.x.into(), pos.y.into());
            settle(app, window, view, "text", last);
        }
        read(app, expected, writes, stage);
        let current = if stage == "discard" {
            "71".to_string()
        } else {
            expected.to_string()
        };
        assert_eq!(value(app), current, "{stage} displayed");
        snapshot(app, &format!("rule-{stage}"));
        let weak = inputs.iter().map(|i| i.downgrade()).collect::<Vec<_>>();
        drop(inputs);
        click(app, "Health Checks", "健康检查");
        settle(
            app,
            window,
            view,
            "text",
            if zh { "全部检测" } else { "Run All Checks" },
        );
        assert!(
            weak.iter().all(|i| i.upgrade().is_none()),
            "{stage}: fields retained"
        );
        read(app, expected, writes, stage);
        eprintln!(
            "rules step {stage} {start} {current} {writes} released {}",
            weak.len()
        );
    }
}
