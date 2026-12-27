use super::*;

struct Preview(Entity<BlockEditorState>, SharedString);

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        super::super::render_preview(
            self.0.clone(),
            self.1.clone(),
            UiTokens::dark_midnight(),
            14.,
            13.,
            MONO_FONT_FAMILY.into(),
            window,
            cx,
        )
    }
}

#[::core::prelude::v1::test]
fn notes_preview_math_replaces_only_nonempty_tex_fences_in_reading_mode() {
    let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
        test_scheduler::TestSchedulerConfig::with_seed(0),
    ));
    let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
    app.update(gpui_kit::init);
    app.update(netcatty_ui::init_markdown_editor);
    let (view, ui) = app.add_window_view(|window, cx| {
        Preview(cx.new(|cx| BlockEditorState::new(window, cx)), "".into())
    });
    ui.simulate_mouse_move(point(px(100.), px(22.)), None, Modifiers::default());
    for (source, formula, bare) in [
        ("~~~tex\n\\[\\frac{1}{2}\\]\n~~~", true, false),
        ("```latex\n$$\\frac{1}{x}$$\n```", true, false),
        ("~~~math\n\\frac{1}{2}\n~~~", false, false),
        ("~~~tex\n \n~~~", false, false),
        ("$$\n\\frac{1}{2}\n$$", false, true),
    ] {
        for readonly in [false, true, false] {
            ui.update(|w, cx| {
                view.update(cx, |v, cx| {
                    v.1 = source.into();
                    v.0.update(cx, |s, cx| {
                        s.set_source(source, cx).unwrap();
                        s.set_readonly(readonly, cx);
                    });
                    cx.notify();
                });
                w.draw(cx).clear(cx);
            });
            assert_eq!(
                ui.debug_bounds("note-dollar-block").is_some(),
                bare,
                "{source}, {readonly}"
            );
            assert_eq!(
                ui.debug_bounds("note-formula-preview").is_some(),
                formula,
                "{source}, {readonly}"
            );
            assert_eq!(
                ui.debug_bounds("note-formula-fraction").is_some(),
                formula,
                "{source}, {readonly}"
            );
            assert_eq!(
                ui.debug_bounds("note-fence-copy").is_some(),
                !bare && !(readonly && formula),
                "{source}, {readonly}"
            );
        }
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_preview_math_matrix_grid_limits_and_script_geometry() {
    let scheduler = std::sync::Arc::new(test_scheduler::TestScheduler::new(
        test_scheduler::TestSchedulerConfig::with_seed(0),
    ));
    let mut app = TestAppContext::build(TestDispatcher::from_scheduler(scheduler), None);
    app.update(gpui_kit::init);
    app.update(netcatty_ui::init_markdown_editor);
    let (view, ui) = app.add_window_view(|window, cx| {
        Preview(cx.new(|cx| BlockEditorState::new(window, cx)), "".into())
    });
    let draw = |ui: &mut VisualTestContext, tex: &str| {
        let source = format!("~~~latex\n{tex}\n~~~");
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.1 = source.clone().into();
                v.0.update(cx, |s, cx| {
                    s.set_source(&source, cx).unwrap();
                    s.set_readonly(true, cx);
                });
                cx.notify();
            });
            w.draw(cx).clear(cx);
        });
    };
    draw(
        ui,
        r"\begin{pmatrix}
      a & b \\
      c & d
    \end{pmatrix}^{-1}",
    );
    let a = ui.debug_bounds("note-formula-cell-0-0").unwrap();
    let b = ui.debug_bounds("note-formula-cell-0-1").unwrap();
    let c = ui.debug_bounds("note-formula-cell-1-0").unwrap();
    assert!(a.size.width > px(0.) && a.size.height > px(0.));
    assert!(a.right() < b.left() && a.bottom() < c.top());
    assert_eq!(a.left(), c.left());
    assert!(ui.debug_bounds("note-formula-upper").unwrap().left() >= b.right());
    for sequence in ["x_i^2", "x^2_i"] {
        draw(ui, sequence);
        let top = ui.debug_bounds("note-formula-upper").unwrap();
        let bottom = ui.debug_bounds("note-formula-lower").unwrap();
        assert_eq!(top.left(), bottom.left());
        assert!(top.bottom() <= bottom.top());
    }
    draw(
        ui,
        r"\sum_{i=1}^n \frac{\alpha_i}{\sqrt[3]{x_i}} \times \left\lVert v \right\rVert",
    );
    for selector in [
        "note-formula-root",
        "note-formula-fraction",
        "note-formula-limits",
    ] {
        assert!(ui.debug_bounds(selector).is_some(), "{selector}");
    }
    draw(ui, r"\begin{aligned}x&=123\\xy&=2\end{aligned}");
    assert!(ui.debug_bounds("note-formula-literal").is_none());
    let short = ui.debug_bounds("note-formula-content-0-0").unwrap();
    let long = ui.debug_bounds("note-formula-content-1-0").unwrap();
    assert!(short.left() > long.left());
    assert_eq!(short.right(), long.right());
    let first = ui.debug_bounds("note-formula-content-0-1").unwrap();
    let second = ui.debug_bounds("note-formula-content-1-1").unwrap();
    assert_eq!(first.left(), second.left());
    assert!(first.right() > second.right());
    draw(
        ui,
        r"f(x)=\begin{cases}x&\text{if }x\geq0\\-x&\text{otherwise}\end{cases}",
    );
    let first = ui.debug_bounds("note-formula-content-0-0").unwrap();
    let second = ui.debug_bounds("note-formula-content-1-0").unwrap();
    assert_eq!(first.left(), second.left());
    assert!(first.right() < second.right());
    assert!(ui.debug_bounds("note-formula-left-fence").unwrap().right() <= first.left());
    assert!(ui.debug_bounds("note-formula-right-fence").is_none());
    draw(ui, r"\begin{matrix}1\end{pmatrix}");
    assert!(ui.debug_bounds("note-formula-literal").is_some());
    assert!(ui.debug_bounds("note-formula-matrix").is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_preview_math_normalizes_only_paired_display_delimiters() {
    for (raw, expected) in [
        ("\u{feff}$$ x $$\u{feff}", "x"),
        ("\\[ \u{feff}a\u{feff} \\]", "a"),
        ("$$x", "$$x"),
        ("$$$", "$$$"),
        ("\u{85}x\u{85}", "\u{85}x\u{85}"),
    ] {
        assert_eq!(normalized(raw), expected);
    }
    assert!(is_tex("\u{feff}LaTeX"));
    assert!(!is_tex("\u{85}tex"));
}
