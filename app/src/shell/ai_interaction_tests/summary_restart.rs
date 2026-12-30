use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;

fn micros() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros()
}

#[::core::prelude::v1::test]
fn summary_restart_first_request() {
    if let Ok(mode) = std::env::var("NETCATTY_SUMMARY_CHILD") {
        return client(&mode);
    }
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    for mode in ["compact", "trusted", "missing", "changed", "trusted", "continued", "import", "compact", "interrupted", "compact", "deleted", "compact", "edited"] {
        let dir = root.path();
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["summary_restart_first_request", "--test-threads=1", "--nocapture"])
            .env("NETCATTY_SUMMARY_CHILD", mode)
            .env("NETCATTY_SUMMARY_PORT", port.to_string())
            .env("NETCATTY_TEST_SUMMARY_KEYRING", if mode == "missing" {dir.join("missing")} else {dir.to_owned()});
        let mut child = cmd.spawn().unwrap();
        listener.set_nonblocking(true).unwrap();
        let start = Instant::now();
        let mut socket = loop {
            if let Ok((socket,_)) = listener.accept() { break socket; }
            assert!(child.try_wait().unwrap().is_none(), "{mode} exited before request");
            if start.elapsed() > Duration::from_secs(30) {let _=child.kill();panic!("{mode} timed out");}
            std::thread::sleep(Duration::from_millis(1));
        };
        socket.set_nonblocking(false).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut reader = BufReader::new(&socket);
        let mut length = 0;
        loop {
            let mut line=String::new();
            assert!(reader.read_line(&mut line).unwrap()>0);
            if line=="\r\n" {break;}
            if let Some(n)=line.to_lowercase().strip_prefix("content-length:"){length=n.trim().parse().unwrap();}
        }
        let mut body=vec![0;length];
        reader.read_exact(&mut body).unwrap();
        let received = micros();
        let started = std::fs::read_to_string(dir.join("started")).unwrap().parse::<u128>().unwrap();
        eprintln!("{mode}: enter_to_request_us={}",received.saturating_sub(started));
        let req:Value=serde_json::from_slice(&body).unwrap();
        let rows=req["messages"].as_array().unwrap();
        let reply=if mode=="compact" {"summary-only-473"} else {"answer"};
        let data=format!("data: {}\n\ndata: [DONE]\n\n",json!({"choices":[{"delta":{"content":reply}}]}));
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();
        drop(socket);
        assert!(child.wait().unwrap().success(),"{mode}");
        if mode=="compact" {assert!(rows[1]["content"].as_str().unwrap().contains("prefix-104:"));continue;}
        let trusted=matches!(mode, "trusted" | "continued");
        let text=serde_json::to_string(rows).unwrap();
        eprintln!("{mode}: messages={} bytes={}",rows.len(),text.len());
        assert_eq!(text.matches("summary-only-473").count(),usize::from(trusted));
        if mode == "continued" {
            assert_eq!(text.matches("prefix-").count(), 1);
            assert_eq!(text.matches("Current user goal: prefix-104:").count(), 1);
        } else {
            assert_eq!(text.matches("prefix-").count(), if trusted {0} else {105});
        }
        assert_eq!(text.matches("fixture result").count(),1);
        assert!(rows.windows(2).any(|w|w[0]["tool_calls"][0]["id"]=="call" && w[1]["tool_call_id"]=="call"));
        for n in 107..116 {
            let expected = if mode == "continued" && n % 2 == 0 { "好的，继续".to_string() } else { format!("recent-{n}") };
            assert_eq!(rows[rows.len()-(117-n)]["content"], expected);
        }
        assert_eq!(rows.last().unwrap()["content"],"Continue");
        if mode!="import" {
            let store=ChatSessionStore::new(dir.into());
            let old=store.read().unwrap().remove(0);
            let mut reset=old.clone();
            reset["messages"].as_array_mut().unwrap().truncate(116);
            if mode == "continued" {
                for n in (108usize..116).step_by(2) { reset["messages"][n]["content"]=json!(format!("recent-{n}")); }
            }
            store.save(reset,Some(&old)).unwrap();
        }
    }
}

fn client(mode:&str) {
    let mut dir=std::path::PathBuf::from(std::env::var_os("NETCATTY_TEST_SUMMARY_KEYRING").unwrap());
    if mode=="missing" {dir.pop();}
    let _seed=VaultRuntime::open_in_dir(dir.clone(),true).unwrap();
    let store=ChatSessionStore::new(dir.clone());
    let port=std::env::var("NETCATTY_SUMMARY_PORT").unwrap().parse::<u16>().unwrap();
    let mut settings=SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    let model=if mode=="changed" {"other"} else {"example"};
    settings.update_settings(|s|{
        s.ai.extras.insert("autoLlmTitle".into(),json!(false));
        s.ai.providers=vec![json!({"id":"local-proof","providerId":"openai-compatible","enabled":true,"baseUrl":format!("http://127.0.0.1:{port}/v1"),"apiKey":"fixture","defaultModel":model,"models":[model]})];
        s.ai.active_provider_id=Some("local-proof".into());s.ai.active_model_id=Some(model.into());
    }).unwrap();
    if mode=="compact" {
        if !store.read().unwrap().is_empty() { store.delete("manual").unwrap(); }
        let mut messages=(0..116).map(|n|json!({"id":format!("m{n}"),"role":if n%2==0{"user"}else{"assistant"},"content":if n<105 {format!("prefix-{n}:{}","sample ".repeat(50))}else{format!("recent-{n}")},"timestamp":1000+n})).collect::<Vec<_>>();
        messages[105]["toolCalls"]=json!([{"id":"call","name":"get_environment","arguments":{}}]);
        messages[106]["role"]=json!("tool");
        messages[106]["toolResults"]=json!([{"toolCallId":"call","toolName":"get_environment","content":"fixture result"}]);
        store.save(json!({"id":"manual","agentId":"catty","title":"Before","createdAt":1700000000000i64,"updatedAt":1700000000000i64,"scope":{"type":"terminal","targetId":"a"},"messages":messages}),None).unwrap();
    } else if mode=="continued" {
        let old=store.read().unwrap().remove(0);
        let mut continued=old.clone();
        for n in (108usize..116).step_by(2) { continued["messages"][n]["content"]=json!("好的，继续"); }
        store.save(continued,Some(&old)).unwrap();
    } else if mode=="interrupted" {
        // Simulate interruption between generation rotation and credential publication.
        let folder=dir.join("catty-summary-generations-v1");
        let entry=std::fs::read_dir(folder).unwrap().next().unwrap().unwrap();
        std::fs::write(entry.path(),[0u8;16]).unwrap();
    } else if mode=="deleted" || mode=="edited" {
        let old=store.read().unwrap().remove(0);
        if mode=="deleted" {
            store.delete("manual").unwrap();
            store.save(old,None).unwrap();
        } else {
            let mut changed=old.clone();
            changed["messages"][0]["content"]=json!("prefix-edited");
            store.save(changed.clone(),Some(&old)).unwrap();
            store.save(old,Some(&changed)).unwrap();
        }
    } else if mode=="import" {
        let file=dir.join("export.json");
        store.export_backup(&file,None).unwrap();
        store.import_backup(&file,crate::runtime::vault_runtime::chat_backup::ImportContext{active_chats:Default::default(),live_targets:["a".to_owned()].into(),message_cap:None}).unwrap();
    }
    let (_,shell,mut ui)=super::super::ui_test_support::offline_window(&dir);
    ui.update(|w,cx|{
        shell.update(cx,|s,cx|{
            s.tabs.push(WorkTabItem{id:"a".into(),title:"A".into(),kind:WorkTabKind::Ssh,distro:None,host_id:None,address:None,status:SessionStatus::Connected});
            s.set_active_tab_id("a".into());s.side_panel_state.open_tool(SidePanelTool::AiCatty);cx.notify();
        });w.render_frame(cx);
    });
    for id in ["ai-header-history","ai-history-row-0"] {super::super::ui_test_support::click(&mut ui,id);}
    ui.update(|w,cx|{
        let key=composer_input_key(&shell.read(cx).side_panel_state.ai,"a");
        UiInputRegistry::focus(&key,w,cx);
        w.input(if mode=="compact" {"/compact"} else {"Continue"},cx);
        std::fs::write(dir.join("started"),micros().to_string()).unwrap();
        w.press("enter",cx);
    });
    await_window(&mut ui,|u|u.debug_bounds("ai-send"));
    let row=store.read().unwrap().remove(0);
    assert_eq!(row["contextCompaction"]["compactedMessageCount"],105);
    if mode!="compact" {assert_eq!(row["messages"][117]["content"],"answer");}
}
