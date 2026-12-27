//! Phase 5. All rounds share one application, vault, package and set of
//! loopback-only SSH servers. No profile reseeding or process restarts.
use super::*;
use crate::chrome::overlays::ToastHub;

#[::core::prelude::v1::test]
fn closing_one_window_removes_its_listener_without_waiting_for_a_toast() {
    let hub = ToastHub::global();
    let other = hub.subscribe();
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    assert_eq!(hub.listener_count(), 2);
    ui.update(|w, _| w.remove_window());
    drop(ui);
    drop(shell);
    wait_closed(&app, || hub.listener_count() == 1);
    assert!(!other.is_closed());
    hub.push(
        crate::chrome::overlays::ToastKind::Info,
        "test",
        None,
        None,
        None,
        None,
    );
    assert!(other.try_recv().is_ok());
    hub.unsubscribe(&other);
    assert_eq!(hub.listener_count(), 0);
    app.quit();
}

pub(super) fn cycles() -> Option<usize> {
    std::env::var("NETCATTY_MONITOR_CYCLES")
        .ok()
        .map(|s| s.parse().unwrap())
}

// A transport being replaced may be neither live nor idle. Require the
// same three cached connections and five traces per selected host as pair().
fn comparable(p: &netcatty_transport::ssh::pool::TransportStats, lines: usize) -> bool {
    p.leases == 0
        && p.pending_dials == 0
        && p.live == 0
        && p.transports == LABELS.len()
        && p.idle == LABELS.len()
        && lines >= 5 * 2
}

#[cfg(target_os = "macos")]
fn sample(stage: &str, round: usize, requests: [usize; 3], nodes: usize, lines: usize) -> bool {
    let (mem, heap) = crate::runtime::plugin_test_memory::sample();
    let p = global_ssh_pool().get_transport_stats();
    if stage == "continuous" && !comparable(&p, lines) {
        return false;
    }
    eprintln!(
        "monitor_sample {}",
        json!({
            "phase":stage,"notifications":ToastHub::global().listener_count(),"round":round,"requests":requests,"nodes":nodes,"strokes":lines,
            "transports":p.transports,"leases":p.leases,"pending":p.pending_dials,"live":p.live,
            "idle":p.idle, "footprint":mem.ri_phys_footprint,"peak":mem.ri_lifetime_max_phys_footprint,
            "allocated":heap.size_in_use,"blocks":heap.blocks_in_use,"reserved":heap.size_allocated
        })
    );
    true
}

#[cfg(not(target_os = "macos"))]
fn sample(_: &str, _: usize, _: [usize; 3], _: usize, _: usize) -> bool {
    panic!("Monitor memory sampling requires macOS")
}

fn drain<T>(f: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "macos")]
    return objc2::rc::autoreleasepool(|_| f());
    #[cfg(not(target_os = "macos"))]
    f()
}

fn idle() -> bool {
    let p = global_ssh_pool().get_transport_stats();
    p.leases == 0 && p.pending_dials == 0 && p.live == 0
}

pub(super) fn continuous(ui: &mut VisualTestContext, view: &str, ticks: &impl Fn() -> [usize; 3]) {
    let Ok(raw) = std::env::var("NETCATTY_MONITOR_SOAK") else {
        return;
    };
    let count: usize = raw.parse().unwrap();
    // Cover replacement of the oldest samples after V1 reaches 1,200 points.
    assert!((1..=2400).contains(&count));
    // A slow draw can span multiple SSH polls. Require a fresh response
    // relative to the last recorded sample, even after such a jump.
    let mut recorded = ticks();
    for round in 1..=count {
        drain(|| {
            let previous = ui.read(|cx| Arc::downgrade(&views::semantic_state(view, cx).unwrap()));
            wait_for(ui, |_| {
                ticks().iter().zip(recorded).all(|(n, old)| *n > old)
                    && idle()
                    && previous.upgrade().is_none()
            });
            pair(ui, view, &[1, 2]);
            // A test window draws on demand without delivering platform frame
            // callbacks. Advance the clock too, or transitions never expire.
            ui.cx
                .background_executor
                .advance_clock(Duration::from_secs(1));
            ui.update(|w, cx| w.simulate_next_frame(cx));
            ui.run_until_parked();
        });
        // Delivering a frame may start another poll. Sample only at rest
        // and fail if we cannot reach it within the normal test deadline.
        let start = Instant::now();
        loop {
            recorded = ticks();
            let (nn, lines) = ui.read(|cx| {
                let t = views::semantic_state(view, cx).unwrap();
                (nodes(&t).len(), strokes(&t))
            });
            if idle() && sample("continuous", round, recorded, nn, lines) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no idle sample");
            drain(|| {
                wait_for(ui, |ui| {
                    let p = global_ssh_pool().get_transport_stats();
                    ui.read(|cx| {
                        views::semantic_state(view, cx).is_some_and(|t| comparable(&p, strokes(&t)))
                    })
                })
            });
        }
    }
}

fn scroll(ui: &mut VisualTestContext) {
    let chip = "plugin-button-✓";
    let start = ui.debug_bounds(chip).expect("comparison chips");
    let position = point(start.center().x, start.center().y + px(80.));
    for step in [-108., 108.] {
        ui.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(step))),
            ..Default::default()
        });
        wait_for(ui, |ui| {
            ui.debug_bounds(chip).is_some_and(|bounds| {
                if step < 0. {
                    bounds.top() < start.top() - px(50.)
                } else {
                    bounds.top() == start.top()
                }
            })
        });
    }
}

fn wait_closed(app: &TestAppContext, test: impl Fn() -> bool) {
    let begin = Instant::now();
    loop {
        app.background_executor
            .advance_clock(Duration::from_millis(10));
        app.run_until_parked();
        app.update(|_| {});
        if test() {
            return;
        }
        assert!(
            begin.elapsed() < Duration::from_secs(5),
            "closing monitor resources"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn reopen(
    app: &TestAppContext,
    appearance: &Entity<crate::theme::AppearanceStore>,
    profile: &Path,
) -> (Entity<NetcattyShell>, VisualTestContext) {
    let (handle, shell) = app.update(|cx| {
        cx.global_mut::<VaultNavSidebarPrefs>()
            .selected_plugin_nav_id = None;
        let settings = SettingsRuntime::open_in_dir(profile.to_owned()).unwrap();
        let vault = VaultRuntime::open_in_dir(profile.to_owned(), true).unwrap();
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1100.), px(900.)),
                ))),
                ..Default::default()
            },
            cx,
            |w, cx| {
                cx.new(|cx| {
                    NetcattyShell::with_storage(
                        appearance.clone(),
                        Some(vault),
                        Some(settings),
                        w,
                        cx,
                    )
                })
            },
        )
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, app);
    ui.update(|w, _| w.activate_window());
    (shell, ui)
}

// Control for system allocations that survive closing the primary window.
// No plugins, credentials, network fixtures or persistent user profile.
#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
#[ignore = "isolated primary window lifetime control for the Monitor replay"]
fn empty_primary_window_baseline() {
    let rounds = cycles().unwrap_or(100);
    assert!((1..=1000).contains(&rounds));
    let root = tempfile::tempdir().unwrap();
    let (app, mut shell, mut ui) = window(root.path());
    let appearance = ui.read(|cx| shell.read(cx).appearance.clone());
    for cycle in 1..=rounds {
        drain(|| {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            ui.update(|w, cx| w.simulate_next_frame(cx));
            ui.run_until_parked();
            assert!(ui.read(|cx| cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty()));
        });
        let weak = shell.downgrade();
        let owner =
            ui.read(|cx| Arc::downgrade(&views::controller(Some(root.path()), cx).unwrap()));
        ui.update(|w, _| w.remove_window());
        drop(shell);
        drop(ui);
        drain(|| {
            wait_closed(&app, || {
                weak.upgrade().is_none() && owner.upgrade().is_none()
            });
            app.background_executor
                .advance_clock(Duration::from_secs(2));
            app.run_until_parked();
        });
        assert_eq!(ToastHub::global().listener_count(), 0);
        assert!(sample("empty", cycle, [0; 3], 0, 0));
        if cycle == rounds {
            break;
        }
        (shell, ui) = drain(|| reopen(&app, &appearance, root.path()));
    }
    drop(appearance);
    app.quit();
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    app: TestAppContext,
    mut shell: Entity<NetcattyShell>,
    mut ui: VisualTestContext,
    view: &str,
    fixture: &Path,
    profile: &Path,
    id: &str,
    open: impl Fn(&mut VisualTestContext, &Entity<NetcattyShell>) -> String,
    rounds: usize,
) {
    assert!((1..=1000).contains(&rounds));
    let runtime = ui.read(TokioRuntime::handle);
    let pool = global_ssh_pool();
    let appearance = ui.read(|cx| shell.read(cx).appearance.clone());
    let audit =
        || LABELS.map(|name| fs::read_to_string(fixture.join(name).join("audit/events")).unwrap());
    let ticks = || audit().map(|s| s.lines().filter(|&x| x == "primary").count());
    let marker = |name: &str| fixture.join("Bravo/audit").join(name);
    let refs = |ui: &VisualTestContext| {
        ui.read(|cx| {
            (
                views::mount(view, cx),
                Arc::downgrade(&views::semantic_state(view, cx).unwrap()),
            )
        })
    };
    for cycle in 1..=rounds {
        let before = ticks();
        drain(|| {
            let host = ui.read(|cx| {
                views::controller(Some(profile), cx)
                    .unwrap()
                    .plugin_host_service()
            });
            wait_for(&mut ui, |ui| {
                ui.debug_bounds("plugin-button-Pause").is_some()
            });
            press(&mut ui, "plugin-button-Pause");
            wait_for(&mut ui, |ui| {
                idle() && ui.debug_bounds("plugin-button-Start").is_some()
            });
            let paused = ticks();
            scroll(&mut ui);
            toggle(&mut ui, view, 0);
            observe(&mut ui, view, "select all", |t| text(t, "3 hosts"));
            toggle(&mut ui, view, 0);
            observe(&mut ui, view, "restore pair", |t| text(t, "2 hosts"));
            assert_eq!(paused, ticks());
            press(&mut ui, "plugin-button-Refresh");
            wait_for(&mut ui, |_| ticks() == paused.map(|n| n + 1) && idle());
            fs::write(marker("hold"), []).unwrap();
            press(&mut ui, "plugin-button-Start");
            wait_for(&mut ui, |_| {
                audit()[1].lines().filter(|&x| x == "waiting").count() == cycle
            });
            assert!(pool.get_transport_stats().leases > 0);
            let (mount, tree) = refs(&ui);
            runtime.block_on(host.set_enabled(id, false)).unwrap();
            ui.update(|_, cx| views::sync_vault_pages(cx));
            wait_for(&mut ui, |ui| {
                mount.upgrade().is_none()
                    && tree.upgrade().is_none()
                    && idle()
                    && ui.read(|cx| views::semantic_state(view, cx).is_none())
            });
            let suspended = ticks();
            fs::write(marker("release"), []).unwrap();
            wait_for(&mut ui, |_| {
                audit()[1].lines().filter(|&x| x == "late").count() == cycle
            });
            fs::remove_file(marker("hold")).unwrap();
            fs::remove_file(marker("release")).unwrap();
            assert_eq!(suspended, ticks());
            runtime.block_on(host.set_enabled(id, true)).unwrap();
            assert_eq!(open(&mut ui, &shell), view);
            observe(&mut ui, view, "reenabled", |t| {
                text(t, "2 hosts") && ticks().iter().zip(suspended).all(|(n, m)| *n > m) && idle()
            });
        });
        let weak = shell.downgrade();
        let owner = ui.read(|cx| Arc::downgrade(&views::controller(Some(profile), cx).unwrap()));
        let (mount, tree) = refs(&ui);
        ui.update(|w, _| w.remove_window());
        drop(shell);
        drop(ui);
        drain(|| {
            wait_closed(&app, || {
                weak.upgrade().is_none()
                    && owner.upgrade().is_none()
                    && mount.upgrade().is_none()
                    && tree.upgrade().is_none()
                    && idle()
            });
            let ttl = pool.get_default_idle_ttl_ms();
            {
                let _guard = runtime.enter();
                pool.set_default_idle_ttl_ms(1);
            }
            wait_closed(&app, || pool.get_transport_stats().transports == 0);
            pool.set_default_idle_ttl_ms(ttl);
            app.background_executor
                .advance_clock(Duration::from_secs(2));
            app.run_until_parked();
            assert!(app.read(|cx| views::semantic_state(view, cx).is_none()));
            assert!(audit().iter().all(|s| !s.contains("denied")));
        });
        let closed = ticks();
        assert!(closed.iter().zip(before).all(|(n, m)| *n >= m + 2));
        assert_eq!(ToastHub::global().listener_count(), 0);
        assert!(sample("closed", cycle, closed, 0, 0));
        // Reuse the app, visual theme, runtime and keybindings; only recreate
        // the primary window. Do not reinstall the UI framework every round.
        (shell, ui) = drain(|| {
            let (shell, mut ui) = reopen(&app, &appearance, profile);
            assert_eq!(open(&mut ui, &shell), view);
            observe(&mut ui, view, "reopen", |t| {
                text(t, "2 hosts") && ticks().iter().zip(closed).all(|(n, m)| *n > m) && idle()
            });
            (shell, ui)
        });
    }
    pair(&mut ui, view, &[1, 2]);
    drop(appearance);
    let (mount, tree) = refs(&ui);
    let weak = shell.downgrade();
    ui.update(|w, _| w.remove_window());
    drop(ui);
    drop(shell);
    wait_closed(&app, || {
        weak.upgrade().is_none() && mount.upgrade().is_none() && tree.upgrade().is_none() && idle()
    });
    let ttl = pool.get_default_idle_ttl_ms();
    {
        let _guard = runtime.enter();
        pool.set_default_idle_ttl_ms(1);
    }
    wait_closed(&app, || pool.get_transport_stats().transports == 0);
    pool.set_default_idle_ttl_ms(ttl);
    let closed = audit();
    let stop = Instant::now();
    wait_closed(&app, || stop.elapsed() > Duration::from_millis(2200));
    assert_eq!(closed, audit());
    app.quit();
}
