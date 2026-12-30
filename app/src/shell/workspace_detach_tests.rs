use super::*;
use super::ui_test_support::{click, wait, window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol as Protocol};
use std::io::{ErrorKind, Read};
use std::net::TcpListener;

#[::core::prelude::v1::test]
fn hidden_lru_revisits_and_evicts_without_replay() {
    use std::io::Write;
    use netcatty_terminal::view::HiddenTabs;
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    let mut policy = netcatty_domain::models::TerminalSettings::default();
    policy.hibernate_hidden_tabs = true;
    ui.update(|w, cx| { w.activate_window(); HiddenTabs::publish(&policy, cx); });
    let mut tabs = ["a", "b", "c"].map(|name| {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        server.set_nonblocking(true).unwrap();
        let (tab, ws, id) = ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.vault_runtime.as_mut().unwrap().upsert_host(Host {
                id: name.into(), label: name.into(), hostname: "127.0.0.1".into(),
                port: Some(server.local_addr().unwrap().port()),
                protocol: Some(Protocol::BuiltIn(BuiltInHostProtocol::Telnet)), ..Default::default()
            }).unwrap();
            let tab = s.create_workspace_targets(false, &[name.to_owned()], cx).unwrap().unwrap();
            s.select_tab(tab.clone(), w, cx);
            let ws = s.workspace_controller.get_workspace(&tab).unwrap();
            let id = ws.read(cx).root.collect_session_ids()[0].clone();
            (tab, ws, id)
        }));
        let mut peer = None;
        wait(&mut ui, "accept", |_| { peer = server.accept().ok(); peer.is_some() });
        let mut peer = peer.unwrap().0;
        let engine = ui.read(|cx| ws.read(cx).panes[&id].read(cx).session.read(cx).engine.clone());
        peer.write_all(b"before-lru\r\n").unwrap();
        wait(&mut ui, "connected", |_| engine.screen_snapshot_text(50).contains("before-lru"));
        let weak = ui.read(|cx| ws.read(cx).panes[&id].downgrade());
        ui.update(|w,cx| shell.update(cx, |s,cx| s.select_tab(VAULT_TAB_ID.to_owned(),w,cx)));
        ui.update(|w,cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(6));
        ui.run_until_parked();
        (tab, weak, peer, engine)
    });
    assert!(tabs[0].1.upgrade().is_none());
    assert!(tabs[1].1.upgrade().is_some() && tabs[2].1.upgrade().is_some());
    tabs[0].2.write_all(b"after-lru\r\n").unwrap();
    wait(&mut ui, "evicted output", |_| tabs[0].3.screen_snapshot_text(50).contains("after-lru"));
    for tab in [&tabs[1].0, &tabs[0].0] {
        ui.update(|w,cx| shell.update(cx, |s,cx| s.select_tab(tab.clone(),w,cx)));
        ui.update(|w,cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(6));
        ui.run_until_parked();
    }
    policy.hibernate_keep_renderer_count = 1;
    ui.update(|_,cx| HiddenTabs::publish(&policy,cx));
    ui.run_until_parked();
    assert!(tabs[1].1.upgrade().is_some() && tabs[2].1.upgrade().is_none());
    let restored = ui.read(|cx| {
        let ws = shell.read(cx).workspace_controller.get_workspace(&tabs[0].0).unwrap();
        let pane = ws.read(cx).panes.values().next().unwrap().read(cx);
        pane.session.read(cx).engine.clone()
    });
    assert!(std::sync::Arc::ptr_eq(&restored, &tabs[0].3));
    let history = restored.screen_snapshot_text(50);
    assert_eq!(history.matches("before-lru").count(), 1);
    assert_eq!(history.matches("after-lru").count(), 1);
    tabs[1].2.shutdown(std::net::Shutdown::Write).unwrap();
    wait(&mut ui, "disconnected warm view", |_| tabs[1].1.upgrade().is_none());
}

#[::core::prelude::v1::test]
fn hidden_tcp080() {
    use std::io::Write;
    use netcatty_terminal::SessionStatus;
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (tab, ws, id) = ui.update(|w,cx| shell.update(cx,|s,cx| {
        s.vault_runtime.as_mut().unwrap().upsert_host(Host {
            id:"probe".into(), label:"probe".into(), hostname:"127.0.0.1".into(),
            port:Some(listener.local_addr().unwrap().port()),
            protocol:Some(Protocol::BuiltIn(BuiltInHostProtocol::Telnet)), ..Default::default()
        }).unwrap();
        let tab=s.create_workspace_targets(false,&["probe".to_owned()],cx).unwrap().unwrap();
        s.select_tab(tab.clone(),w,cx);
        let ws=s.workspace_controller.get_workspace(&tab).unwrap();
        let id=ws.read(cx).root.collect_session_ids()[0].clone();
        (tab,ws,id)
    }));
    let mut accepted=None;
    wait(&mut ui,"accept", |_| { accepted=listener.accept().ok(); accepted.is_some() });
    let mut peer=accepted.unwrap().0;
    peer.set_nonblocking(true).unwrap();
    let pane=ui.read(|cx| ws.read(cx).panes[&id].clone());
    let session=ui.read(|cx| pane.read(cx).session.clone());
    let engine=ui.read(|cx| session.read(cx).engine.clone());
    wait(&mut ui,"connected",|ui|ui.read(|cx|session.read(cx).status==SessionStatus::Connected && pane.read(cx).probe_bound()));
    let original=pane.entity_id();
    drop(pane);
    use netcatty_terminal::view::HiddenTabs;
    let mut policy = netcatty_domain::models::TerminalSettings::default();
    ui.update(|_,cx| HiddenTabs::publish(&policy,cx));
    let switch=|ui:&mut VisualTestContext, t:String| {
        ui.update(|w,cx|shell.update(cx,|s,cx|s.select_tab(t,w,cx)));
        ui.update(|w,cx|w.render_frame(cx));
        ui.run_until_parked();
    };
    let advance = |ui: &mut VisualTestContext, seconds| {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(seconds));
        ui.run_until_parked();
    };
    switch(&mut ui, VAULT_TAB_ID.to_owned());
    advance(&mut ui, 6);
    ui.read(|cx| assert_eq!(ws.read(cx).panes[&id].entity_id(), original));
    switch(&mut ui, tab.clone());
    policy.hibernate_hidden_tabs = true;
    ui.update(|_,cx| HiddenTabs::publish(&policy,cx));
    switch(&mut ui, VAULT_TAB_ID.to_owned());
    advance(&mut ui, 4);
    switch(&mut ui, tab.clone());
    advance(&mut ui, 2);
    ui.read(|cx| assert_eq!(ws.read(cx).panes[&id].entity_id(), original));
    switch(&mut ui, VAULT_TAB_ID.to_owned());
    advance(&mut ui, 4);
    policy.hibernate_hidden_tabs = false;
    ui.update(|_,cx| HiddenTabs::publish(&policy,cx));
    advance(&mut ui, 2);
    ui.read(|cx| assert_eq!(ws.read(cx).panes[&id].entity_id(), original));
    switch(&mut ui, tab.clone());
    policy.hibernate_hidden_tabs = true;
    policy.hibernate_hidden_tabs_delay_sec = 9;
    policy.hibernate_keep_renderer_count = 0;
    ui.update(|_,cx| HiddenTabs::publish(&policy,cx));
    peer.write_all(b"history-080\r\n").unwrap();
    wait(&mut ui,"visible output", |_|engine.screen_snapshot_text(300).contains("history-080"));
    let hide=|ui:&mut VisualTestContext| {
        let weak = ui.read(|cx| ws.read(cx).panes[&id].downgrade());
        switch(ui,VAULT_TAB_ID.to_owned());
        advance(ui, 8);
        assert!(weak.upgrade().is_some());
        advance(ui, 1);
        assert!(weak.upgrade().is_none(), "hidden view retained after expiry");
        advance(ui, 55);
        ui.read(|cx| assert!(!ws.read(cx).panes.contains_key(&id)));
    };
    hide(&mut ui);
    for i in 0..96 {
        writeln!(peer, "line-080-{i:03}\r").unwrap();
    }
    peer.write_all(b"hidden-080\r\n").unwrap();
    wait(&mut ui,"hidden output", |_|engine.screen_snapshot_text(300).contains("hidden-080"));
    switch(&mut ui,tab.clone());
    ui.read(|cx|{
        let current=&ws.read(cx).panes[&id];
        assert_ne!(current.entity_id(), original);
        assert_eq!(current.read(cx).session.entity_id(),session.entity_id());
        assert!(current.read(cx).probe_bound());
    });
    ui.simulate_keystrokes("x");
    ui.simulate_keystrokes("q");
    let mut rx=vec![];
    wait(&mut ui,"first key", |_| {
        let mut buf=[0;512];
        match peer.read(&mut buf) {
            Ok(0)=>panic!("early EOF"), Ok(n)=>rx.extend_from_slice(&buf[..n]),
            Err(e) if e.kind()==ErrorKind::WouldBlock=>(), Err(e)=>panic!("{e}"),
        }
        rx.contains(&b'q')
    });
    hide(&mut ui);
    peer.write_all(b"last-080").unwrap();
    peer.shutdown(std::net::Shutdown::Write).unwrap();
    wait(&mut ui,"remote EOF", |ui|ui.read(|cx|session.read(cx).status==SessionStatus::Disconnected));
    switch(&mut ui,tab.clone());
    ui.read(|cx|assert_eq!(ws.read(cx).panes[&id].read(cx).session.entity_id(),session.entity_id()));
    let all=engine.read_screen_context("head",0,300);
    assert!(!all.has_more_after);
    let mut rest = all.content.as_str();
    for i in 0..96 {
        let line = format!("line-080-{i:03}");
        assert_eq!(all.content.matches(&line).count(), 1);
        rest = rest.split_once(&line).unwrap().1;
    }
    for marker in ["history-080","hidden-080","last-080"] { assert_eq!(all.content.matches(marker).count(),1); }
    assert!(all.content.find("history-080")<all.content.find("hidden-080"));
    assert!(all.content.find("hidden-080")<all.content.find("last-080"));
    assert!(rx.ends_with(b"xq"),"{rx:?}");
    assert_eq!(rx.iter().filter(|&&b|b==b'x').count(),1);
    assert_eq!(listener.accept().unwrap_err().kind(),ErrorKind::WouldBlock);
    hide(&mut ui);
    ui.update(|_,cx| shell.update(cx, |s,cx| s.close_tab(&tab,cx)));
    ui.read(|cx| assert!(!ws.read(cx).has_session(&id)));
}

#[::core::prelude::v1::test]
fn pane_drag_cancel_and_detach_route_first_key_to_original_connections() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.update(|w, _| assert!(w.is_window_active()));
    let servers = [0, 1].map(|_| {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        server.set_nonblocking(true).unwrap();
        server
    });
    let (tab, ws, ids) = ui.update(|w, cx| shell.update(cx, |s, cx| {
        let hosts = ["drag".to_owned(), "neighbor".to_owned()];
        for (id, server) in hosts.iter().zip(&servers) {
            s.vault_runtime.as_mut().unwrap().upsert_host(Host {
                id: id.clone(), label: id.clone(), hostname: "127.0.0.1".into(),
                port: Some(server.local_addr().unwrap().port()),
                protocol: Some(Protocol::BuiltIn(BuiltInHostProtocol::Telnet)),
                ..Default::default()
            }).unwrap();
        }
        let tab = s.create_workspace_targets(false, &hosts, cx).unwrap().unwrap();
        s.select_tab(tab.clone(), w, cx);
        let ws = s.workspace_controller.get_workspace(&tab).unwrap();
        ws.update(cx, |view, cx| view.toggle_view_mode(cx));
        let ids = ws.read(cx).root.collect_session_ids();
        (tab, ws.clone(), ids)
    }));
    let mut clients = servers.each_ref().map(|server| {
        let mut client = None;
        wait(&mut ui, "original connection", |_| {
            client = server.accept().ok();
            client.is_some()
        });
        let socket = client.unwrap().0;
        socket.set_nonblocking(true).unwrap();
        socket
    });
    wait(&mut ui, "both panes connected", |ui| ui.read(|cx| {
        ids.iter().all(|id| ws.read(cx).panes[id].read(cx).session.read(cx).status == netcatty_terminal::SessionStatus::Connected)
    }));
    let old = ui.read(|cx| ids.iter().map(|id| ws.read(cx).panes[id].downgrade()).collect::<Vec<_>>());
    ui.update(|_,cx| netcatty_terminal::view::HiddenTabs::publish(&netcatty_domain::models::TerminalSettings {
        hibernate_hidden_tabs: true, hibernate_keep_renderer_count: 0, ..Default::default()
    },cx));
    ui.update(|w,cx| shell.update(cx, |s,cx| s.select_tab(VAULT_TAB_ID.to_owned(),w,cx)));
    ui.update(|w,cx| w.render_frame(cx));
    ui.run_until_parked();
    ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(6));
    ui.run_until_parked();
    assert!(old.iter().all(|weak| weak.upgrade().is_none()));
    ui.read(|cx| assert_eq!(shell.read(cx).snapshot_terminal_workspace(&tab,cx).unwrap().panes.len(), 2));
    ui.update(|w,cx| shell.update(cx, |s,cx| s.select_tab(tab.clone(),w,cx)));
    ui.update(|w,cx| w.render_frame(cx));
    ui.run_until_parked();
    click(&mut ui, Box::leak(format!("workspace-terminal-pane-{}", ids[1]).into_boxed_str()));
    let handle = Box::leak(format!("terminal-pane-drag-handle-{}", ids[0]).into_boxed_str());
    let start = ui.debug_bounds(handle).unwrap().center();
    let drag = |ui: &mut VisualTestContext, end| {
        ui.simulate_event(MouseMoveEvent { position: start, ..Default::default() });
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        for position in [start + point(px(36.), px(6.)), end] {
            ui.simulate_event(MouseMoveEvent {
                position, pressed_button: Some(MouseButton::Left), ..Default::default()
            });
            if position != end {
                ui.read(|cx| assert_eq!(cx.global::<netcatty_terminal::workspace::PaneDragPointer>().session_id, ids[0]));
            }
            ui.update(|w, cx| w.render_frame(cx));
        }
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
    };
    let mut key = |ui: &mut VisualTestContext, index: usize, text: &str| {
        ui.simulate_keystrokes(text);
        wait(ui, text, |_| {
            for (i, socket) in clients.iter_mut().enumerate() {
                let mut data = [0; 256];
                match socket.read(&mut data) {
                    Ok(0) => panic!("original connection closed"),
                    Ok(n) if data[..n].contains(&text.as_bytes()[0]) => {
                        assert_eq!(i, index);
                        return true;
                    }
                    Ok(_) => (),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => (),
                    Err(e) => panic!("{e}"),
                }
            }
            false
        });
    };
    drag(&mut ui, point(px(1320.), px(240.)));
    key(&mut ui, 1, "q");
    ui.read(|cx| assert_eq!(shell.read(cx).active_tab_id, tab));
    let width = ui.update(|w, _| w.viewport_size().width);
    for outside in [point(width + px(150.), px(20.)), point(px(-1.), px(20.)), point(px(205.), px(-1.))] {
        drag(&mut ui, outside);
        ui.read(|cx| assert_eq!(shell.read(cx).active_tab_id, tab));
    }
    drag(&mut ui, point(px(205.), px(18.)));
    ui.read(|cx| assert!(shell.read(cx).active_tab_id.starts_with("tab-detached-")));
    key(&mut ui, 0, "z");
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(tab.clone(), w, cx)));
    ui.update(|w, cx| w.render_frame(cx));
    key(&mut ui, 1, "v");
    ui.update(|w,cx| shell.update(cx, |s,cx| s.select_tab(VAULT_TAB_ID.to_owned(),w,cx)));
    ui.update(|w,cx| w.render_frame(cx));
    ui.run_until_parked();
    ui.update(|_,cx| shell.update(cx, |s,cx| s.close_tab(&tab,cx)));
    ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(6));
    ui.run_until_parked();
    ui.read(|cx| assert!(shell.read(cx).workspace_controller.sessions.get_session(&ids[1]).is_none()));
    for server in servers {
        assert!(matches!(server.accept(), Err(e) if e.kind() == ErrorKind::WouldBlock));
    }
    app.quit();
}
