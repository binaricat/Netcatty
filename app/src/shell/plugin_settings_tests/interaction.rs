//! Exercise the plugin-to-dialog boundary with an isolated GPUI test clipboard.
use super::*;
use crate::chrome::plugins::remote_surface::HostDrawnPageStatus;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::runtime::plugin_host_views as views;
use gpui_kit::EntityInputHandler;

use netcatty_transport::traits::PluginHostService;
use std::io::Write;

// Simulate a second mouse release after the preceding prompt was dismissed.
fn repeated_approval(ui: &mut VisualTestContext) {
    let position = ui.debug_bounds("plugin-approve").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    ui.run_until_parked();
}

fn probe(path: &std::path::Path) {
    let manifest = serde_json::json!({
        "manifestVersion":1,"id":"com.example.interactions","name":"interactions","publisher":"example",
        "version":"1.0.0","displayName":"Interactions","main":{"browser":"index.js"},
        "engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "features":{"required":["views.host-drawn","views.vault-pages"],"optional":["host.interactions"]},
        "activationEvents":["onView:com.example.interactions.page"],"permissions":{"required":["views"],"optional":["ui.interact","clipboard.read","clipboard.write"]},
        "contributes":{"views":[{"id":"com.example.interactions.page","title":"Interactions","location":"vault-page"}]}
    });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("netcatty.plugin.json", options).unwrap();
    writer.write_all(manifest.to_string().as_bytes()).unwrap();
    writer.start_file("index.js", options).unwrap();
    writer
        .write_all(
            r#"
export default {activate(api) {
  const view="com.example.interactions.page";
  api.subscriptions.add(api.views.onDidReceiveMessage(view,async m=>{
    if (m.kind!=="host-ui.open") return;
    const items = [{id:"x",label:"Same",description:"Other"},
        {id:"a",label:"Same",description:"第一组"},
        {id:"b",label:"Same",description:"第二组"}];
    let text="ok";
    try {
      const reject = async promise => {
        try { await promise; } catch { return; }
        throw Error("unexpected approval");
      };
      await reject(api.ui.quickPick("Duplicate",[items[0],items[0]]));
      await reject(api.ui.quickPick("Long list",Array.from({length:101},(_,i)=>({id:String(i),label:"x"}))));
      await reject(api.ui.input("Invalid","一".repeat(1366)));
      await reject(api.clipboard.writeText("invalid\0text","Reject NUL"));
      if (await api.ui.quickPick("Choose",items)!=="b") throw Error("wrong choice");
      if (await api.ui.quickPick("Refine",items)!=="b") throw Error("filter changed selection");
      if (await api.ui.quickPick("Click",items)!=="x") throw Error("mouse pick");
      if (await api.ui.quickPick("Cancel",items)!==undefined) throw Error("picker cancel");
      const choices = Array.from({length:100},(_,i)=>({id:String(i),label:"Node",description:"Region"}));
      choices[1].label="节点".repeat(90);
      choices[2].description="region-".repeat(40);
      for (const i of [98,99]) {
        choices[i].label="Node ".repeat(20);
        choices[i].description="区域".repeat(40)+(i===99?"末项":"其他");
      }
      if (await api.ui.quickPick("Inspect",choices)!=="99") throw Error("long choice");
      if (await api.ui.input("Limit","")!=="测".repeat(1365)+"a") throw Error("boundary input");
      if (await api.ui.input("Type","")!=="测试") throw Error("input");
      const prefix = "远程数据".repeat(15);
      const review = {destructive:true,message:"Continue?",cancelLabel:prefix+"取消删除",confirmLabel:prefix+"确认删除"};
      if (await api.ui.confirm({...review,title:"检查".repeat(58)+"仅取消"})) throw Error("confirm cancel");
      if (!await api.ui.confirm({...review,title:"再次确认"})) throw Error("confirm accept");
      for(const url of ["http://example.invalid","file:///x","https://a:b@example.invalid","https://exa mple.invalid","https://example.invalid/"+ "x".repeat(2048)]) await reject(api.ui.openExternalUrl({url}));
      if(await api.ui.openExternalUrl({url:"https://cancel.invalid"})) throw Error("url cancel");
      if(!await api.ui.openExternalUrl({url:"https://EXAMPLE.invalid:443/foo/../bar",title:"Visit"})) throw Error("url open");
      await reject(api.ui.openExternalUrl({url:"https://failure.invalid"}));
      await reject(api.clipboard.readText("Oversize"));
      for (let i=0;i<8;i++) {
        if (await api.clipboard.readText("Cancel")!==undefined) throw Error("clipboard cancel");
      }
      if (await api.clipboard.readText("Share")!=="已预览") throw Error("wrong snapshot");
      if (await api.clipboard.writeText("private","Cancel write")) throw Error("cancelled write");
      if (!await api.clipboard.writeText("verified","Write")) throw Error("write");
    } catch(e) { text=String(e); }
    api.views.postMessage(view,{kind:"host-ui.v2.update",instanceId:m.instanceId,sequence:1,
      ops:[{op:"insert",parentId:"~",index:0,node:{id:"t",kind:"text",text}}]});
    if (text==="ok") await api.clipboard.readText("Disable while previewing");
  }));
}};
"#
            .as_bytes(),
        )
        .unwrap();
    writer.finish().unwrap();
}

#[::core::prelude::v1::test]
fn quick_pick_and_explicit_clipboard_consent() {
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("probe.ncpkg");
    probe(&package);
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, _| w.activate_window());
    let opened = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    ui.update(|_, cx| {
        shell.update(cx, |shell, _| {
            let calls = opened.clone();
            shell.open_external_url = Some(std::sync::Arc::new(move |url| {
                calls.lock().unwrap().push(url.to_owned());
                if url == "https://failure.invalid/" {
                    return Err(std::io::Error::other("unavailable"));
                }
                Ok(())
            }));
        })
    });
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    runtime
        .block_on(host.set_enabled(&plugin.id, true))
        .unwrap();
    for permission in ["ui.interact", "clipboard.read", "clipboard.write"] {
        let policy = host
            .permission_snapshot(&plugin.id, &plugin.version)
            .unwrap();
        host.set_permission_mode(&plugin.id, permission, "allow", &policy.policy_revision)
            .unwrap();
    }
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let id = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
        let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
        let page = prefs.plugin_pages[0].clone();
        prefs.selected_plugin_nav_id = Some(page.nav_id);
        cx.refresh_windows();
        page.plugin_view_id
    });
    let wait = |ui: &mut VisualTestContext, selector| {
        eprintln!("waiting for {selector}");
        wait_for(ui, |ui| {
            ui.read(|cx| {
                if let HostDrawnPageStatus::Error(e) = views::render_state(&id, cx) {
                    panic!("{e}");
                }
                if let Some(t) =
                    views::semantic_state(&id, cx).and_then(|v| v.node("t").map(|n| n.text.clone()))
                {
                    panic!("premature response {t}");
                }
            });
            ui.debug_bounds(selector).is_some()
        });
    };
    let write = |ui: &mut VisualTestContext, text: &str| {
        ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())))
    };
    wait(&mut ui, "plugin-prompt-choices-option-2");
    let first = ui.read(|cx| {
        shell
            .read(cx)
            .plugin_prompts
            .front()
            .unwrap()
            .prompt_input()
    });
    ui.update(|w, cx| {
        first.upgrade().unwrap().update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "组", Some(1..1), w, cx);
            assert!(input.is_composing());
        })
    });
    ui.simulate_keystrokes("enter");
    ui.update(|w, cx| {
        first
            .upgrade()
            .expect("IME confirmation cannot submit a dialog")
            .update(cx, |input, cx| {
                input.replace_text_in_range(Some(0..1), "组", w, cx);
            })
    });
    wait_for(&mut ui, |ui| {
        ui.debug_bounds("plugin-prompt-choices-option-2").is_none()
    });
    assert!(ui.debug_bounds("plugin-prompt-choices-option-1").is_some());
    ui.update(|w, cx| {
        let field = first.upgrade().unwrap();
        assert!(field.focus_handle(cx).is_focused(w), "picker input not focused");
        assert!(!field.read(cx).is_composing());
    });
    ui.simulate_keystrokes("down enter");
    wait(&mut ui, "plugin-prompt-choices-option-2");
    assert!(first.upgrade().is_none(), "search input still retained");
    click(&mut ui, "plugin-prompt-choices-option-2");
    ui.update(|w, cx| {
        let field = shell.read(cx).plugin_prompts.front().unwrap().prompt_input();
        field.upgrade().unwrap().update(cx, |input, cx| {
            input.replace_text_in_range(None, "组", w, cx);
        });
    });
    wait_for(&mut ui, |ui| {
        ui.debug_bounds("plugin-prompt-choices-option-2").is_none()
    });
    assert!(ui.debug_bounds("plugin-prompt-choices-option-1").is_some());
    click(&mut ui, "plugin-approve");
    wait(&mut ui, "plugin-prompt-choices-option-2");
    click(&mut ui, "plugin-prompt-choices-option-0");
    click(&mut ui, "plugin-approve");
    wait(&mut ui, "plugin-prompt-choices-option-2");
    ui.update(|w, cx| w.input("no match", cx));
    wait_for(&mut ui, |ui| {
        ui.debug_bounds("plugin-prompt-choices-option-0").is_none()
    });
    ui.simulate_keystrokes("down enter");
    assert!(ui.debug_bounds("plugin-approve").is_some());
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "plugin-prompt-choices-option-99");
    let short = ui.debug_bounds("plugin-prompt-choices-option-0").unwrap();
    let label = ui.debug_bounds("plugin-prompt-choices-option-1").unwrap();
    let description = ui.debug_bounds("plugin-prompt-choices-option-2").unwrap();
    eprintln!("quickPick row heights: {:?}, {:?}, {:?}", short.size.height, label.size.height, description.size.height);
    assert!(label.size.height > short.size.height + px(25.));
    assert!(description.size.height > short.size.height + px(25.));
    assert!(description.top() >= label.bottom());
    ui.simulate_keystrokes("up");
    wait_for(&mut ui, |ui| {
        let last = ui.debug_bounds("plugin-prompt-choices-option-99").unwrap();
        last.top() >= short.top() && last.bottom() <= short.top() + px(256.)
    });
    ui.update(|w, cx| w.input("末项", cx));
    wait_for(&mut ui, |ui| {
        ui.debug_bounds("plugin-prompt-choices-option-1").is_none()
            && ui.debug_bounds("plugin-prompt-choices-option-0").is_some()
    });
    click(&mut ui, "plugin-prompt-choices-option-0");
    click(&mut ui, "plugin-approve");
    wait(&mut ui, "plugin-prompt-input");
    // Enter can arrive before the first frame reflecting a paste or correction.
    let limit_field = ui.read(|cx| shell.read(cx).plugin_prompts.front().unwrap().prompt_input());
    let replace_and_enter = |ui: &mut VisualTestContext, range, value: &str| {
        ui.update(|w, cx| {
            let field = limit_field.upgrade().expect("editable input");
            field.update(cx, |input, cx| input.replace_text_in_range(range, value, w, cx));
            assert_eq!(field.read(cx).value().as_ref(), value);
            let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
            w.dispatch_event(gpui_kit::PlatformInput::KeyDown(gpui_kit::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }), cx);
            w.dispatch_event(gpui_kit::PlatformInput::KeyUp(gpui_kit::KeyUpEvent { keystroke }), cx);
        });
        ui.run_until_parked();
    };
    replace_and_enter(&mut ui, None, &"测".repeat(1366));
    assert!(limit_field.upgrade().is_some(), "oversize input closed before correction");
    wait(&mut ui, "plugin-input-error");
    replace_and_enter(&mut ui, Some(0..1366), &("测".repeat(1365) + "a"));
    wait_for(&mut ui, |_| limit_field.upgrade().is_none());
    wait(&mut ui, "plugin-prompt-input");
    assert!(ui.debug_bounds("plugin-input-error").is_none());
    ui.update(|w, cx| w.input("测试", cx));
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "plugin-cancel");
    repeated_approval(&mut ui);
    ui.read(|cx| {
        let prompts = &shell.read(cx).plugin_prompts;
        let prompt = prompts.front().expect("second click approved a new confirmation");
        assert_eq!(prompt.fixture_confirmation("com.example.interactions")["destructive"], true);
    });
    let title = ui.debug_bounds("plugin-interaction-title").unwrap();
    assert!(title.size.height > px(40.), "long confirmation title truncated");
    let viewport = ui.update(|window, _| window.viewport_size());
    let check_actions = |ui: &mut VisualTestContext| {
        let dialog = ui.debug_bounds("plugin-operation").unwrap();
        let cancel = ui.debug_bounds("plugin-cancel").unwrap();
        let approve = ui.debug_bounds("plugin-approve").unwrap();
        eprintln!("confirmation bounds {dialog:?} cancel={cancel:?} approve={approve:?}");
        for button in [cancel, approve] {
            assert!(button.left() >= dialog.left() && button.right() <= dialog.right());
            assert!(button.top() >= dialog.top() && button.bottom() <= dialog.bottom());
            assert!(button.size.height > px(36.), "64-character caption truncated");
        }
        assert!(cancel.bottom() <= approve.top(), "actions overlap");
    };
    check_actions(&mut ui);
    click(&mut ui, "plugin-cancel");
    wait_for(&mut ui, |ui| {
        ui.read(|cx| {
            shell.read(cx).plugin_prompts.front().is_some_and(|prompt| {
                prompt.fixture_confirmation("com.example.interactions")["title"] == "再次确认"
            })
        })
    });
    ui.simulate_resize(gpui_kit::size(px(380.), px(680.)));
    wait_for(&mut ui, |ui| {
        ui.debug_bounds("plugin-operation").is_some_and(|b| b.size.width <= px(348.))
    });
    check_actions(&mut ui);
    click(&mut ui, "plugin-approve");
    ui.simulate_resize(viewport);
    wait(&mut ui, "plugin-url-preview");
    repeated_approval(&mut ui);
    assert!(opened.lock().unwrap().is_empty());
    click(&mut ui, "plugin-cancel");
    wait(&mut ui, "plugin-url-preview");
    assert!(opened.lock().unwrap().is_empty());
    click(&mut ui, "plugin-approve");
    assert_eq!(*opened.lock().unwrap(), vec!["https://example.invalid/bar"]);
    wait(&mut ui, "plugin-url-preview");
    click(&mut ui, "plugin-approve");
    assert_eq!(opened.lock().unwrap().len(), 2);
    write(&mut ui, &"x".repeat((4 << 20) + 1));
    wait(&mut ui, "plugin-approve");
    click(&mut ui, "plugin-approve");
    let preview_field = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            shell
                .read(cx)
                .plugin_prompts
                .front()
                .unwrap()
                .preview_field()
        })
    };
    write(&mut ui, "不共享");
    for cycle in 1..=8 {
        wait(&mut ui, "plugin-approve");
        assert!(ui.debug_bounds("plugin-clipboard-preview").is_none());
        click(&mut ui, "plugin-approve");
        wait(&mut ui, "plugin-clipboard-preview");
        let old = preview_field(&mut ui);
        if cycle == 1 {
            repeated_approval(&mut ui);
            assert!(old.upgrade().is_some(), "double-click shared preview");
        }
        ui.simulate_keystrokes("escape");
        wait_for(&mut ui, |_| old.upgrade().is_none());
        finish_input_cycle(&mut ui, cycle);
    }
    write(&mut ui, "已预览");
    wait(&mut ui, "plugin-approve");
    click(&mut ui, "plugin-approve");
    wait(&mut ui, "plugin-clipboard-preview");
    write(&mut ui, "未预览");
    click(&mut ui, "plugin-approve");
    wait(&mut ui, "plugin-clipboard-preview");
    let pending_write = preview_field(&mut ui);
    repeated_approval(&mut ui);
    assert!(pending_write.upgrade().is_some(), "double-click wrote clipboard");
    click(&mut ui, "plugin-cancel");
    wait(&mut ui, "plugin-clipboard-preview");
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
        "未预览"
    );
    click(&mut ui, "plugin-approve");
    wait_for(&mut ui, |ui| {
        ui.read(|cx| {
            views::semantic_state(&id, cx)
                .and_then(|v| v.node("t").map(|n| n.text.clone()))
                .is_some_and(|s| {
                    assert_eq!(s.as_str(), "ok");
                    true
                })
        })
    });
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
        "verified"
    );
    wait_for(&mut ui, |ui| ui.debug_bounds("plugin-approve").is_some());
    click(&mut ui, "plugin-approve");
    wait_for(&mut ui, |ui| {
        ui.debug_bounds("plugin-clipboard-preview").is_some()
    });
    let old = preview_field(&mut ui);
    let owner = ui.read(|cx| views::mount(&id, cx));
    runtime
        .block_on(host.set_enabled(&plugin.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        owner.upgrade().is_none()
            && old.upgrade().is_none()
            && ui.read(|cx| shell.read(cx).plugin_prompts.is_empty())
    });
    app.quit();
}
