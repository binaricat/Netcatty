use super::*;
use netcatty_domain::{models::PluginConnectionConfig, storage::Device, MemorySecretStore};
use std::io::Write;
use tokio::time::timeout;

const ID: &str = "org.example.gateway";
const AUTH: &str = "org.example.gateway.login";
const CONNECT: &str = "org.example.gateway.shell";
const JS: &str = r#"
export default {activate(api){
  const sign=api.pluginId+".login",shell=api.pluginId+".shell";
  const cred={kind:"credential",id:"example-opaque-id-0000"};
  const auth=new Map();
  api.subscriptions.add(api.providers.register(sign,"authentication",({operation,payload})=>{
    const id=payload.operationId;
    if(operation==="begin"){
      if(payload.connectionProviderId!==shell||payload.credential.id!==cred.id) throw Error();
      auth.set(id,true);
      if(payload.configuration.url==="device")return {status:"challenge",challenge:{
        id:"device",kind:"deviceCode",title:"Sign in",userCode:"ABCD",
        verificationUri:"https://example.invalid/device",expiresAt:Date.now()+650
      }};
      return {status:"challenge",challenge:{id:"confirm",kind:"choice",title:"Select",multiple:true,choices:[{id:"X",label:"X"},{id:"Y",label:"Y"}]}};
    }
    if(operation==="cancel"){auth.delete(id);return;}
    if(!auth.has(id))throw Error();
    if(payload.challengeId==="confirm"){
      if(payload.response.join()!=="Y,X")throw Error();
      return {status:"challenge",challenge:{id:"secret",kind:"otp",title:"Verify"}};
    }
    auth.delete(id);
    if(payload.response?.kind!=="secret-lease"||payload.response.operationId!==id||
       Object.keys(payload.response).sort().join()!=="expiresAt,id,kind,operationId")throw Error();
    return {status:"authenticated",credential:cred};
  }));
  api.subscriptions.add(api.providers.register(shell,"connection",{
    async probe({payload}){
      const config=payload.configuration;
      if(!config.url)return {available:true};
      if(config.url==="check-scope"){
        for(const method of ["set","get","getPlaintext","delete"]){
          try {await api.secrets[method]("other","forbidden");return {available:false}}catch{}
        }
        return {available:true};
      }
      const token=config.vault?cred:await api.secrets.set("key","only-the-host-can-inject");
      const lease=await api.credentials.createLease(token,{operationId:"network:"+config.url,purpose:"Test isolated request",extra:"strip"});
      if(lease.kind!=="secret-lease"||JSON.stringify(lease).includes("only-the-host"))throw Error();
      if(config.rotate)await api.secrets.set("key","replacement");
      const res=await api.network.request({url:config.url+"/ping",credentialLease:lease});
      return {available:res.status===200};
    },
    validateConfiguration(){return {valid:true,issues:[]}},
    async open({payload,output}){
      if(payload.authenticationProviderId!==sign||payload.credential?.id!==cred.id||auth.size) throw Error();
      await output.write(new TextEncoder().encode("ok"));
      return {connectionId:"shell",status:"connected"};
    },
    resize(){},signal(){},close(){},reconnect(){},getStatus(){return {status:"connected"}}
  }));
}};
"#;
fn write_gateway(pkg: &std::path::Path, origin: &str, version: &str) {
    let mut output = zip::ZipWriter::new(std::fs::File::create(pkg).unwrap());
    let manifest = json!({
        "manifestVersion":1,"name":"gateway","id":ID,"version":version,"publisher":"Example",
        "displayName":"Gateway","engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "main":{"browser":"index.js"},"activationEvents":[format!("onProvider:{AUTH}"),format!("onProvider:{CONNECT}")],
        "features":{"required":["network.credential-lease"]},
        "permissions":{"required":["provider.connection","provider.authentication",{"permission":"network","resources":[origin]},"vault.credentials"],"optional":[{"permission":"secrets","resources":["secret:key"]}]},
        "contributes":{"providers":[{"id":AUTH,"label":"Login","kind":"authentication"},{"id":CONNECT,"label":"Shell","kind":"connection","configurationSchema":{"type":"object","additionalProperties":false,"properties":{"url":{"type":"string"},"vault":{"type":"boolean"},"rotate":{"type":"boolean"}}}}]}
    });
    for (path, body) in [
        ("netcatty.plugin.json", manifest.to_string()),
        ("index.js", JS.to_string()),
    ] {
        output
            .start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(body.as_bytes()).unwrap();
    }
    output.finish().unwrap();
}

async fn fixture(
    origin: &str,
) -> (
    tempfile::TempDir,
    Arc<DefaultPluginHostService>,
    HostProvider,
) {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("gateway.ncpkg");
    write_gateway(&pkg, origin, "1.0.0");
    let device = Device::new(
        tmp.path().join("vault"),
        Arc::new(MemorySecretStore::default()),
    );
    let host = Arc::new(
        DefaultPluginHostService::new(tmp.path().join("plugins")).with_device(Some(device)),
    );
    host.install_ncpkg(&pkg).await.unwrap();
    host.set_enabled(ID, true).await.unwrap();
    for name in [
        "provider.connection",
        "provider.authentication",
        "secrets",
        "network",
        "vault.credentials",
    ] {
        let rev = host
            .permission_snapshot(ID, "1.0.0")
            .unwrap()
            .policy_revision;
        host.set_permission_mode(ID, name, "allow", &rev).unwrap();
    }
    let item = host.providers("connection", "en").unwrap().pop().unwrap();
    (tmp, host, item)
}
fn config() -> PluginConnectionConfig {
    PluginConnectionConfig {
        provider_id: CONNECT.into(),
        configuration: json!({}),
        authentication_provider_id: Some(AUTH.into()),
        credential_id: Some("example-opaque-id-0000".into()),
        extras: Default::default(),
    }
}

#[tokio::test]
async fn approved_challenges_are_scoped_and_invalid_answers_never_connect() {
    let (_tmp, host, item) = fixture("https://example.invalid").await;
    let mut prompts = host.plugin_requests();
    let stop = CancellationToken::new();
    assert!(host
        .check_connection(item.clone(), json!(false), false, stop.clone())
        .await
        .is_err());
    assert_eq!(
        host.check_connection(item.clone(), json!({}), false, stop.clone())
            .await
            .unwrap()["valid"],
        true
    );
    assert_eq!(
        host.check_connection(item, json!({}), true, stop.clone())
            .await
            .unwrap()["available"],
        true
    );
    for action in ["invalid", "deny", "approve", "lock"] {
        let h = host.clone();
        let token = stop.child_token();
        let task = tokio::spawn(async move {
            h.connect_terminal("sample".into(), config(), 80, 24, token)
                .await
        });
        let pick = timeout(Duration::from_secs(5), prompts.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pick.method, "ui.quickPick");
        assert_eq!(pick.permission, "provider.authentication");
        if action == "invalid" {
            pick.respond(Ok(Some(json!(["X", "X"]))));
        } else {
            pick.respond(Ok(Some(json!(["Y", "X"]))));
            let otp = timeout(Duration::from_secs(5), prompts.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(otp.method, "ui.input");
            assert_eq!(otp.args[2]["kind"], "otp");
            if action == "lock" {
                host.set_plugins_locked(true)
            }
            if action == "deny" {
                otp.deny()
            } else {
                otp.respond(Ok(Some(json!("testing-otp"))))
            }
        }
        let opened = timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        if action == "approve" {
            opened.unwrap().close().await.unwrap()
        } else {
            assert!(opened.is_err())
        }
        assert!(host.connection_ids.lock().is_empty());
    }
}

#[tokio::test]
async fn expired_device_code_dismisses_an_outstanding_prompt_and_rejects_late_consent() {
    let (_tmp, host, _) = fixture("https://example.invalid").await;
    let mut prompts = host.plugin_requests();
    let mut config = config();
    config.configuration = json!({"url":"device"});
    let task = tokio::spawn(async move {
        host.connect_terminal("sample".into(), config, 80, 24, CancellationToken::new())
            .await
    });
    let request = timeout(Duration::from_secs(5), prompts.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(request.method, "ui.openExternalUrl");
    assert_eq!(request.args[2]["kind"], "deviceCode");
    timeout(Duration::from_secs(3), request.cancellation.cancelled())
        .await
        .unwrap();
    request.respond(Ok(Some(json!(true))));
    assert!(timeout(Duration::from_secs(3), task)
        .await
        .unwrap()
        .unwrap()
        .is_err());
}

#[tokio::test]
async fn lease_scope_ttl_one_shot_and_revocation() {
    let stop = CancellationToken::new();
    let a = CredentialLeases::new(stop.clone());
    let b = CredentialLeases::new(stop.child_token());
    let issue = |ttl| {
        a.issue(
            "network:https://example.invalid",
            zeroize::Zeroizing::new("test".to_string()),
            ttl,
        )
    };
    let operation = "network:https://example.invalid";
    let lease = issue(30000).unwrap();
    assert!(b.consume(&lease, operation).await.is_err());
    assert!(a
        .consume(&lease, "network:https://unrelated.invalid")
        .await
        .is_err());
    assert_eq!(a.consume(&lease, operation).await.unwrap().as_str(), "test");
    assert!(a.consume(&lease, operation).await.is_err());
    let lease = issue(1).unwrap();
    tokio::time::sleep(Duration::from_millis(4)).await;
    assert!(a.consume(&lease, operation).await.is_err());
    for _ in 0..128 {
        issue(30000).unwrap();
    }
    assert!(issue(30000).is_err());
    a.revoke_operation(operation);
    let lease = issue(30000).unwrap();
    stop.cancel();
    assert!(a.consume(&lease, operation).await.is_err());
}

#[tokio::test]
async fn installed_plugin_network_uses_host_resolution_and_rejects_rotated_records() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (_tmp, host, item) = fixture(&url).await;
    let mut prompts = host.plugin_requests();
    host.workers.policy.panel.write().grant(
        ID, "network", &url, "session", Some("fixture".into()), Some("1.0.0".into()),
    );
    let check = |vault, rotate| {
        host.check_connection(
            item.clone(),
            json!({"url":url,"vault":vault,"rotate":rotate}),
            true,
            CancellationToken::new(),
        )
    };
    let test = async {
        for vault in [false, true] {
            let server = async {
                if vault {
                    let request = prompts.recv().await.unwrap();
                    assert_eq!(request.method, "credentials.createLease");
                    assert_eq!(request.permission, "vault.credentials");
                    assert!(request.args[1].get("extra").is_none());
                    let runtime = request.runtime_id;
                    request.authorize_credential();
                    let consume = prompts.recv().await.unwrap();
                    assert_eq!(consume.method, "credentials.resolveLease");
                    assert_eq!(consume.runtime_id, runtime);
                    consume.respond_credential("only-the-host-can-inject".to_owned());
                }
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    assert!(request.len() < 16384);
                    request.push(stream.read_u8().await.unwrap());
                }
                assert!(String::from_utf8(request)
                    .unwrap()
                    .to_lowercase()
                    .contains("\r\nauthorization: bearer only-the-host-can-inject\r\n"));
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
            };
            let (result, _) = tokio::join!(check(vault, false), server);
            assert_eq!(result.unwrap()["available"], true);
        }
        assert!(check(false, true).await.is_err());
        assert_eq!(
            host.check_connection(
                item.clone(),
                json!({"url":"check-scope"}),
                true,
                CancellationToken::new()
            )
            .await
            .unwrap()["available"],
            true
        );
        let forbidden = url.replace("127.0.0.1", "localhost");
        assert!(host
            .check_connection(
                item.clone(),
                json!({"url":forbidden}),
                true,
                CancellationToken::new()
            )
            .await
            .is_err());
        let revision = host
            .permission_snapshot(ID, "1.0.0")
            .unwrap()
            .policy_revision;
        host.set_permission_mode(ID, "secrets", "deny", &revision)
            .unwrap();
        assert!(check(false, false).await.is_err());
        assert!(timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err());
    };
    timeout(Duration::from_secs(8), test).await.unwrap();
}

#[tokio::test]
async fn revoke_cancels_in_flight_local_http_and_requires_a_new_endpoint_decision() {
    use tokio::{io::AsyncReadExt, net::TcpListener};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (_tmp, host, _) = fixture(&url).await;
    let mut prompts = host.plugin_requests();
    let check = || {
        let item = host.providers("connection", "en").unwrap().pop().unwrap();
        host.check_connection(item, json!({"url":url}), true, CancellationToken::new())
    };
    host.workers.policy.panel.write().grant(
        ID, "network", &url, "session", Some("fixture".into()), Some("1.0.0".into()),
    );
    timeout(Duration::from_secs(8), async {
        // Revoke after the peer sees the request but before it sends a response.
        let peer = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut header = Vec::new();
            while !header.ends_with(b"\r\n\r\n") {
                assert!(header.len() < 16384);
                header.push(socket.read_u8().await.unwrap());
            }
            host.revoke_grants(ID).unwrap();
            assert!(host.permission_snapshot(ID, "1.0.0").unwrap().grants.is_empty());
            let mut buf = [0u8; 1];
            assert_eq!(socket.read(&mut buf).await.unwrap(), 0);
        };
        let (result, ()) = tokio::join!(check(), peer);
        assert!(result.is_err());

        let deny = async {
            let request = prompts.recv().await.unwrap();
            assert_eq!(request.method, "network.request");
            assert_eq!(request.resource, url);
            assert!(request.ask);
            request.deny();
        };
        let (result, ()) = tokio::join!(check(), deny);
        assert!(result.is_err());
        assert!(timeout(Duration::from_millis(100), listener.accept()).await.is_err());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn network_decision_must_belong_to_a_live_prompt_in_the_current_profile() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tmp, host, _) = fixture(&url).await;
    let (_other_tmp, other, _) = fixture(&url).await;
    let _other_requests = other.plugin_requests();
    let mut prompts = host.plugin_requests();
    let upgrade = tmp.path().join("gateway-next.ncpkg");
    write_gateway(&upgrade, &url, "1.1.0");
    let original = tmp.path().join("gateway.ncpkg");

    for action in ["disable", "upgrade", "rollback", "lock", "revoke", "replace listener"] {
        let item = host.providers("connection", "en").unwrap().pop().unwrap();
        let check = host.check_connection(
            item, json!({"url":url}), true, CancellationToken::new(),
        );
        let decide = async {
            let request = prompts.recv().await.unwrap();
            assert_eq!(request.method, "network.request");
            assert_eq!(request.resource, url);
            assert!(request.ask && request.allow_session_scope);
            assert!(!other.grant_session_permission(&request));
            assert!(other.permission_snapshot(ID, "1.0.0").unwrap().grants.is_empty());
            if matches!(action, "disable" | "upgrade" | "rollback" | "revoke") {
                assert!(host.grant_session_permission(&request));
                let snapshot = host.permission_snapshot(ID, &request.version).unwrap();
                assert_eq!(snapshot.grants.len(), 1);
                assert_eq!(snapshot.grants[0].resource, url);
                assert!(snapshot.grants[0].matches_current_activation);
            }
            // Simulate a queued confirmation completing after a lifecycle change.
            match action {
                "disable" => {
                    host.set_enabled(ID, false).await.unwrap();
                    host.set_enabled(ID, true).await.unwrap();
                }
                "upgrade" => assert_eq!(host.install_ncpkg(&upgrade).await.unwrap().version, "1.1.0"),
                "rollback" => assert_eq!(host.install_ncpkg(&original).await.unwrap().version, "1.0.0"),
                "lock" => {
                    host.set_plugins_locked(true);
                    host.set_plugins_locked(false);
                }
                "revoke" => host.revoke_grants(ID).unwrap(),
                "replace listener" => prompts = host.plugin_requests(),
                _ => unreachable!(),
            }
            assert!(!host.grant_session_permission(&request), "{action}");
            assert!(host.permission_snapshot(ID, &request.version).unwrap().grants.is_empty());
            request.deny();
        };
        timeout(Duration::from_secs(5), async {
            let (result, ()) = tokio::join!(check, decide);
            assert!(result.is_err(), "{action}");
        })
        .await
        .unwrap_or_else(|_| panic!("missing local confirmation after {action}"));
    }
    assert!(timeout(Duration::from_millis(100), listener.accept()).await.is_err());
}
