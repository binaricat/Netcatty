use super::*;

#[tokio::test]
async fn script_log_cleanup_is_per_run_and_runs_once_on_every_exit() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (opened, started) = async_channel::bounded(8);
    let runner = ScriptRunner::default().with_session_hooks(ScriptSessionHooks {
        start_session_log: Some(Arc::new(move |_, _| {
            opened.try_send(()).unwrap();
            Ok(99)
        })),
        stop_session_log: Some(Arc::new({
            let calls = calls.clone();
            move |sid, token| {
                calls.lock().push((sid.to_owned(), token));
                Ok(())
            }
        })),
        ..Default::default()
    });
    for (i, end) in [
        "",
        "throw Error('failure')",
        "await nct.session.stopLog()",
        "await nct.sleep(30000)",
    ]
    .iter()
    .enumerate()
    {
        let source = format!("await nct.session.stopLog(); await nct.session.startLog(); {end}");
        let h = runner
            .start(
                dummy_request("owned", &source),
                Arc::new(DummyTransport::new("owned")),
                Arc::default(),
            )
            .unwrap();
        tokio::time::timeout(Duration::from_secs(2), started.recv())
            .await
            .unwrap()
            .unwrap();
        if i == 3 {
            h.stop();
        }
        let summary = tokio::time::timeout(Duration::from_secs(2), h.wait())
            .await
            .unwrap();
        assert_eq!(
            summary.status == ScriptRunStatus::Completed,
            i == 0 || i == 2
        );
        assert_eq!(calls.lock().len(), i + 1);
        assert_eq!(calls.lock()[i], ("owned".into(), 99));
    }
}

#[tokio::test]
async fn send_line_ignores_old_output_and_retains_the_immediate_reply() {
    for expression in [
        "waitForText('old', 25)",
        "waitForRegex(/old/i, 25)",
        "waitForAny(['old', /OLD/], 25)",
    ] {
        let buf = Arc::new(ScriptOutputBuffer::default());
        buf.push_bytes(b"old\r\n");
        let tr = Arc::new(DummyTransport {
            immediate_output: Some(buf.clone()),
            ..DummyTransport::new("fresh")
        });
        let source = format!(
            r#"
            await nct.screen.sendLine("run");
            let expired=false;
            try {{ await nct.screen.{expression}; }} catch(e) {{ expired=true; }}
            if (!expired) throw Error("stale output");
            await nct.screen.waitForText("lab $", 100);
        "#
        );
        let result = ScriptRunner::default()
            .start(dummy_request("fresh", &source), tr, buf)
            .unwrap()
            .wait()
            .await;
        assert_eq!(
            result.status,
            ScriptRunStatus::Completed,
            "{:?}",
            result.error
        );
    }
}

#[tokio::test]
async fn official_form_and_choice_options_reach_the_host_with_types_and_labels() {
    let (tx, rx) = async_channel::bounded(2);
    let runner = ScriptRunner::default().with_dialogs(tx);
    let source = r#"
        let rejected=false;
        try { await nct.dialog.form({fields:[{type:"bogus",name:"bad"}]}); } catch(e) { rejected=true; }
        if (!rejected) throw Error("invalid form accepted");
        const values=await nct.dialog.form({title:"Deploy",submitLabel:"Go",cancelLabel:"Back",fields:[
            {type:"select",name:"env",options:[{value:"dev",label:"Development",disabled:true},{value:"prod",label:"Production",description:"Live"}]},
            {type:"checkbox",name:"restart",defaultValue:true},
            {type:"number",name:"count",min:1,visibleWhen:{field:"restart",truthy:true}}
        ]});
        if(values.count!==3 || values.env!=="prod" || !values.restart) throw Error("bad types");
    "#;
    let handle = runner
        .start(
            dummy_request("form", source),
            Arc::new(DummyTransport::new("form")),
            Arc::default(),
        )
        .unwrap();
    let dialog = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    let ScriptDialogKind::Form { fields, labels } = dialog.kind else {
        panic!()
    };
    assert_eq!(labels.title, "Deploy");
    assert_eq!(labels.submit, "Go");
    assert_eq!(labels.cancel, "Back");
    assert_eq!(fields[0].field_type, "select");
    assert_eq!(fields[0].default_value, "prod");
    assert_eq!(fields[0].options[1].description, "Live");
    assert_eq!(fields[1].field_type, "checkbox");
    assert_eq!(fields[2].field_type, "number");
    dialog
        .response
        .send(ScriptDialogReply::Submitted(
            json!({"env":"prod","count":3,"restart":true}),
        ))
        .await
        .unwrap();
    assert_eq!(handle.wait().await.status, ScriptRunStatus::Completed);
}
