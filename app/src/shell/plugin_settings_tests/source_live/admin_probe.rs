//! Only the throwaway PostgreSQL instance started by postgres-search-cancel.mjs.
use super::*;

fn choose(page: &mut Live<'_>, prefix: &str) {
    let matches = |n: &Node| {
        n.kind == "Button"
            && n.props["title"]
                .as_str()
                .is_some_and(|s| s.starts_with(prefix))
    };
    page.wait(prefix, |all| all.iter().any(|n| matches(n)));
    page.ui.update(|_, cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        let buttons: Vec<_> = nodes(&tree).into_iter().filter(|n| matches(n)).collect();
        assert_eq!(buttons.len(), 1);
        views::send_semantic(
            page.view,
            &views::mount(page.view, cx),
            json!({"type":"click","nodeId": buttons[0].id.as_ref()}),
            cx,
        )
        .unwrap();
    });
}

fn confirm_icon(page: &mut Live<'_>, selector: &'static str) {
    let bounds = page.ui.debug_bounds(selector).unwrap();
    let icon = point(bounds.left() + px(14.), bounds.center().y);
    page.ui
        .simulate_mouse_move(icon, None, Modifiers::default());
    page.ui.simulate_click(icon, Modifiers::default());
}

pub(super) fn run(page: &mut Live<'_>, config: &Value) {
    let signals = std::path::PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap());
    let tag = config["fixtureTag"].as_str().unwrap();
    assert!(tag.len() == 16 && tag.bytes().all(|b| b.is_ascii_hexdigit()));
    let role = format!("gpui_tmp_{tag}");
    let pid = config["fixturePid"].as_u64().unwrap();
    let sql = format!("SELECT pg_cancel_backend({pid})");
    let drop_sql = format!("DROP ROLE IF EXISTS \"{role}\";");

    click(page.ui, "plugin-button-Workbench Tools");
    page.text("Server Monitor");
    click(page.ui, "plugin-button-Server Monitor");
    page.text("Overview");
    choose(page, "Processlist (");
    page.text("Hide idle / sleep");
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Filter by user, db, state, or SQL...",
        tag,
    );
    page.text(&pid.to_string());
    // Only the synthetic sleeper has the random tag in its statement.
    page.wait("only the fixture session", |all| {
        all.iter().any(|n| n.text.starts_with("1 / ")) && all.iter().any(|n| n.text.contains(tag))
    });
    let disabled = |all: &[&Node], title: &str| {
        all.iter()
            .any(|n| n.kind == "Button" && n.props["title"] == title && n.props["disabled"] == true)
    };
    page.wait("read-only process actions", |all| {
        disabled(all, "Cancel") && disabled(all, "Kill")
    });
    click(page.ui, "plugin-button-Cancel");
    click(page.ui, "plugin-button-Kill");
    click(page.ui, "plugin-button-Read-Only Mode");
    page.text("Writable");
    page.ui.read(|cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        assert!(!nodes(&tree)
            .iter()
            .any(|n| matches!(n.text.as_str(), "Terminate Session" | "Cancel Query")));
    });
    std::fs::write(signals.join("read-only-checked"), []).unwrap();
    page.wait("read-only verified by observer", |_| {
        signals.join("read-only-verified").is_file()
    });
    click(page.ui, "plugin-button-Cancel");
    page.text(&sql);
    confirm_icon(page, "plugin-button-Confirm");
    page.wait("independent statement cancellation", |_| {
        signals.join("sleeper-cancelled").is_file()
    });
    page.wait("confirmation released", |all| {
        !all.iter().any(|n| n.text == sql)
    });
    // The same disposable backend now holds an uncommitted fixture row.
    // A new tag forces a fresh process list after the query cancellation.
    let terminate = format!("SELECT pg_terminate_backend({pid})");
    let filter = |page: &mut Live<'_>, value: &str| {
        page.change(
            "Input",
            |n| n.props["placeholder"] == "Filter by user, db, state, or SQL...",
            value,
        );
    };
    let marker = format!("terminate-{tag}");
    for execute in [false, true] {
        filter(page, &marker);
        page.wait("fresh disposable session", |all| {
            all.iter().any(|n| n.text.starts_with("1 / "))
                && all.iter().any(|n| n.text == pid.to_string())
                && all.iter().any(|n| n.text.contains(&marker))
        });
        // The first frame may still use equal table tracks. Require the
        // complete action inside the viewport, then use normal hit testing.
        let kill = "plugin-button-Kill";
        let width = page.ui.update(|w, _| w.viewport_size().width);
        wait_for(page.ui, |ui| {
            ui.debug_bounds(kill)
                .is_some_and(|b| b.left() >= px(0.) && b.right() <= width)
        });
        eprintln!(
            "process action {:?}, viewport {width:?}",
            page.ui.debug_bounds(kill)
        );
        click(page.ui, kill);
        page.text("Terminate Session");
        page.text(&terminate);
        if !execute {
            // A previously opened confirmation must also obey a later lock.
            click(page.ui, "plugin-button-Writable");
            page.wait("read-only pending confirmation", |all| {
                disabled(all, "Confirm")
            });
            confirm_icon(page, "plugin-button-Confirm");
            // Hide the row's own Cancel Query button before dismissing the preview.
            filter(page, &format!("absent-{tag}"));
            page.wait("empty process filter", |all| {
                all.iter().any(|n| n.text.starts_with("0 / "))
                    && all.iter().any(|n| n.text == terminate)
            });
            click(page.ui, "plugin-button-Cancel");
            page.wait("termination dismissed", |all| {
                !all.iter().any(|n| n.text == terminate)
            });
            std::fs::write(signals.join("kill-dismissed"), []).unwrap();
            page.wait("fixture query still active", |_| {
                signals.join("kill-retained").is_file()
            });
            click(page.ui, "plugin-button-Read-Only Mode");
            page.text("Writable");
        } else {
            confirm_icon(page, "plugin-button-Confirm");
            page.wait("fixture disconnected and rolled back", |_| {
                signals.join("kill-verified").is_file()
            });
            page.wait("terminated process removed", |all| {
                all.iter().any(|n| n.text.starts_with("0 / "))
                    && !all
                        .iter()
                        .any(|n| n.text == terminate || n.text == pid.to_string())
            });
        }
    }
    click(page.ui, "plugin-button-Close Server Monitor");
    page.wait("server monitor closed", |all| {
        !all.iter().any(|n| n.text == "Hide idle / sleep")
    });

    click(page.ui, "plugin-button-Workbench Tools");
    page.text("Users & Roles");
    click(page.ui, "plugin-button-Users & Roles");
    page.wait("role filter", |all| {
        all.iter()
            .any(|n| n.props["placeholder"] == "Filter users / roles...")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Filter users / roles...",
        &role,
    );
    choose(page, &role);
    page.wait("selected temporary role", |all| {
        all.iter().filter(|n| n.text == role).count() >= 2
    });
    for execute in [false, true] {
        click(page.ui, "plugin-button-Drop User");
        page.text("Confirm Drop User SQL");
        page.wait("exact disposable role SQL", |all| {
            all.iter()
                .any(|n| n.props["value"] == drop_sql || n.text == drop_sql)
        });
        if execute {
            confirm_icon(page, "plugin-button-Execute Drop");
            page.wait("role removed on server", |_| {
                signals.join("dropped").is_file()
            });
        } else {
            click(page.ui, "plugin-button-Cancel");
            page.wait("preview dismissed", |all| {
                !all.iter().any(|n| n.text == "Confirm Drop User SQL")
            });
            std::fs::write(signals.join("dismissed"), []).unwrap();
            page.wait("role retained after cancel", |_| {
                signals.join("retained").is_file()
            });
        }
    }
    page.wait("role removed from list", |all| {
        !all.iter().any(|n| n.text == role)
    });
}
