//! Send real Tab/Shift-Tab events through rows above and below the drawer viewport.
use super::*;

pub(super) fn replay(
    ui: &mut VisualTestContext,
    view: &str,
    fields: &RefCell<Vec<gpui_kit::WeakEntity<InputState>>>,
) {
    for i in 3..=12 {
        click(ui, ADD_COLUMN);
        until(ui, view, |_, ui| {
            preview(ui, view).is_some_and(|s| s.contains(&format!("\"col_{i}\"")))
        });
    }
    let start = ui.read(|cx| {
        fields
            .borrow()
            .iter()
            .filter_map(|f| f.upgrade())
            .find(|e| e.read(cx).value().as_ref() == "col_6")
            .expect("sixth column")
    });
    let at = ui.read(|cx| start.read(cx).input_bounds().center());
    let top = ui.debug_bounds("plugin-button-Close").unwrap().bottom();
    let bottom = ui.debug_bounds(CREATE).unwrap().top();
    ui.update(|w, _| {
        let rows = w.find_all_by_label("Remove column");
        assert_eq!(rows.len(), 12);
        assert!(rows[5].visible() && !rows[11].visible());
        eprintln!(
            "before Tab, last row {:?}, header bottom {top:?}, footer top {bottom:?}",
            rows[11].bounds()
        );
    });
    ui.simulate_click(at, Modifiers::default());
    ui.update(|w, cx| assert!(start.read(cx).focus_handle(cx).is_focused(w)));
    drop(start);
    // Each column has three inputs, Remove, four flags, then Comment.
    let mut position = 5 * 9;
    let mut focus = ui.update(|w, cx| w.focused(cx).unwrap().downgrade());
    for (key, destination) in [("tab", 11 * 9), ("shift-tab", 0)] {
        while position != destination {
            keys::key(ui, key);
            position = if position < destination {
                position + 1
            } else {
                position - 1
            };
            ui.update(|w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx)
            });
            ui.run_until_parked();
            let row = position / 9;
            let slot = position % 9;
            let input = ui.update(|w, cx| {
                let next = w.focused(cx).expect("tab lost focus").downgrade();
                assert_ne!(next, focus);
                focus = next;
                fields
                    .borrow()
                    .iter()
                    .filter_map(|f| f.upgrade())
                    .find(|e| e.read(cx).focus_handle(cx).is_focused(w))
            });
            let b = match slot {
                3 => {
                    assert!(input.is_none());
                    ui.update(|w, _| {
                        let rows = w.find_all_by_label("Remove column");
                        assert!(rows[row].visible());
                        rows[row].bounds()
                    })
                }
                4..=7 => {
                    assert!(input.is_none());
                    ui.debug_bounds(FLAGS[row * 4 + slot - 4])
                        .expect("column flag")
                }
                _ => ui.read(|cx| {
                    let field = input.as_ref().expect("expected focused input").read(cx);
                    let expected = match slot {
                        0 => "name",
                        1 => "type",
                        2 => "Default",
                        8 => "Comment",
                        _ => unreachable!(),
                    };
                    assert_eq!(field.presentation().placeholder().as_ref(), expected);
                    let b = field.input_bounds();
                    if slot == 0 {
                        let value = match row {
                            0 => "id".to_owned(),
                            1 => "name".to_owned(),
                            _ => format!("col_{}", row + 1),
                        };
                        assert_eq!(field.value().as_ref(), value);
                        eprintln!("{key} {value} top {:?}, bottom {:?}", b.top(), b.bottom());
                    }
                    b
                }),
            };
            assert!(
                b.top() >= top && b.bottom() <= bottom && b.size.height > px(0.),
                "{key} row {} slot {slot} not in drawer {b:?}",
                row + 1
            );
        }
        ui.update(|w, _| {
            let rows = w.find_all_by_label("Remove column");
            let first = destination == 0;
            assert_eq!((rows[0].visible(), rows[11].visible()), (first, !first));
            eprintln!(
                "after {key} first/last row {:?} {:?}",
                rows[0].bounds(),
                rows[11].bounds()
            );
        });
    }
    click(ui, "plugin-button-Cancel");
    until(ui, view, |_, ui| {
        preview(ui, view).is_none()
            && fields.borrow().iter().all(|f| f.upgrade().is_none())
            && focus.upgrade().is_none()
    });
    eprintln!(
        "released {} fields and focus after 54 Tabs and 99 reverse Tabs",
        fields.take().len()
    );
}

// debug_bounds requires static selectors. Keep their indices in the original
// drawer's checkbox order without leaking dynamic selectors into the process.
macro_rules! flags {
    ($($index:literal),*) => { [$(concat!("plugin-checkbox-", stringify!($index))),*] };
}
const FLAGS: [&str; 48] = flags!(
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47
);
