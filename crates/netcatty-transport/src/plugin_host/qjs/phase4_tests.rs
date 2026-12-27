use super::*;
use crate::plugin_host::HostViewSession;
use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rsa::{
    KeySize, OAEP_SHA1_MGF1SHA1, OaepPrivateDecryptingKey, PrivateDecryptingKey,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const DB_VIEW: &str = "com.example.db.workbench";

#[test]
fn qjs_webcrypto_rsa_oaep_scram_dataview_and_random_uuid() {
    let private_key = PrivateDecryptingKey::generate(KeySize::Rsa2048).unwrap();
    let public_der = private_key.public_key().as_der().unwrap();
    let spki_b64 = STANDARD.encode(public_der.as_ref());

    let rt = Runtime::new().unwrap();
    let context = Context::full(&rt).unwrap();
    let encrypted_b64: String = context.with(|ctx| {
        codecs::install(&ctx).unwrap();
        crypto::install(&ctx).unwrap();
        let script = format!(
            r#"(async () => {{
                const uuid = crypto.randomUUID();
                if (!/^[0-9a-f]{{8}}-[0-9a-f]{{4}}-4[0-9a-f]{{3}}-[89ab][0-9a-f]{{3}}-[0-9a-f]{{12}}$/.test(uuid)) {{
                    throw new Error("bad uuid: " + uuid);
                }}
                const bin = atob("{spki_b64}");
                const der = new Uint8Array(bin.length);
                for (let i = 0; i < bin.length; i++) der[i] = bin.charCodeAt(i);
                const key = await crypto.subtle.importKey(
                    "spki",
                    der,
                    {{ name: "RSA-OAEP", hash: "SHA-1" }},
                    false,
                    ["encrypt"]
                );
                const raw = new Uint8Array([0, 1, 2, 109, 121, 115, 113, 108, 45, 112, 119, 0, 99]);
                // Test subarray + DataView BufferSource handling
                const slice = raw.subarray(3, 12);
                const dv = new DataView(raw.buffer, 3, 8);
                if (new TextDecoder("utf-8").decode(dv) !== "mysql-pw") {{
                    throw new Error("dataview decode failed");
                }}
                const ct = new Uint8Array(await crypto.subtle.encrypt({{ name: "RSA-OAEP" }}, key, slice));
                let out = "";
                for (let i = 0; i < ct.length; i++) out += String.fromCharCode(ct[i]);
                return btoa(out);
            }})()"#
        );
        let promise: rquickjs::Promise = ctx.eval(script).unwrap();
        promise.finish::<String>().unwrap()
    });

    let ciphertext = STANDARD.decode(encrypted_b64).unwrap();
    let oaep_priv = OaepPrivateDecryptingKey::new(private_key).unwrap();
    let mut plaintext = vec![0u8; 256];
    let decrypted = oaep_priv
        .decrypt(&OAEP_SHA1_MGF1SHA1, &ciphertext, &mut plaintext, None)
        .unwrap();
    assert_eq!(decrypted, b"mysql-pw\0");
}

#[tokio::test]
async fn qjs_byte_stream_local_requires_host_confirmation_and_chunks_512kib() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 16_384];
        loop {
            let n = sock.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            sock.write_all(&buf[..n]).await.unwrap();
        }
        let _ = sock.shutdown().await;
    });

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let entry = dir.path().join("index.js");
    let source = format!(
        r#"
import {{ definePlugin }} from "@netcatty/plugin-sdk";
export default definePlugin({{
  async activate(ctx) {{
    if (!ctx.enabledFeatures.has("network.byte-streams")) throw new Error("missing feature");
    // Secrets are isolated from storage
    await ctx.secrets.set("db.pw.1", "super-secret");
    if (await ctx.secrets.getPlaintext("db.pw.1") !== "super-secret") throw new Error("secret read");
    if ((await ctx.storage.keys()).includes("db.pw.1")) throw new Error("secret leaked to storage");
    await ctx.secrets.delete("db.pw.1");
    if (await ctx.secrets.getPlaintext("db.pw.1") !== undefined) throw new Error("secret delete");

    // Localhost HTTP without host approval MUST trigger interactive ask (denied by host below)
    let httpDenied = false;
    try {{
      await ctx.network.request({{ url: "http://127.0.0.1:{port}/health", method: "GET" }});
    }} catch {{ httpDenied = true; }}
    if (!httpDenied) throw new Error("expected localhost HTTP confirmation denial");

    // Localhost byte stream without prior approval MUST trigger interactive ask, then succeed once approved
    const conn = await ctx.network.connect({{
      endpoint: "tcp://127.0.0.1:{port}",
      allowLocal: true,
    }});

    // Write a 512 KiB payload (> 256 KiB!) to verify sequential 64 KiB chunking + full-duplex echo
    const big = new Uint8Array(524288);
    for (let i = 0; i < big.length; i++) big[i] = i & 0xff;
    const reader = (async () => {{
      let total = 0;
      let checksum = 0;
      while (total < big.length) {{
        const chunk = await conn.readable.read();
        if (chunk === null) break;
        for (let i = 0; i < chunk.length; i++) {{
          if (chunk[i] !== ((total + i) & 0xff)) throw new Error("byte mismatch at " + (total + i));
          checksum = (checksum + chunk[i]) & 0xffffffff;
        }}
        total += chunk.length;
      }}
      return total;
    }})();
    await conn.writable.write(big);
    await conn.writable.end();
    const total = await reader;
    await conn.close();
    if (total !== 524288) throw new Error("short echo: " + total);

    // Unauthorized feature (host-byte-streams not declared) must reject
    let hostDenied = false;
    try {{
      await ctx.network.connectViaHost({{ hostBindingToken: "hb_x", endpoint: "tcp://127.0.0.1:5432" }});
    }} catch {{ hostDenied = true; }}
    if (!hostDenied) throw new Error("expected connectViaHost denial");

    ctx.subscriptions.add(ctx.views.onDidReceiveMessage("{DB_VIEW}", msg => {{
      if (msg.kind !== "host-ui.open") return;
      ctx.views.postMessage("{DB_VIEW}", {{
        kind: "host-ui.v2.update",
        instanceId: msg.instanceId,
        sequence: 1,
        ops: [{{ op: "insert", parentId: "~", index: 0, node: {{ kind: "text", id: "ok", text: String(total) }} }}]
      }});
    }}));
  }}
}});
"#
    );
    fs::write(&entry, source).unwrap();

    let device = netcatty_domain::storage::Device::new(
        dir.path().join("profile"),
        Arc::new(netcatty_domain::MemorySecretStore::default()),
    );
    let service = super::super::DefaultPluginHostService::new(PathBuf::new())
        .with_device(Some(device));
    let mut host_rx = service.plugin_requests();
    let broker = service.byte_streams();
    let manifest = json!({
        "id": "com.example.db",
        "version": "0.3.6",
        "features": { "required": ["views.host-drawn", "network.byte-streams"] },
        "permissions": {
            "required": ["views", "storage", "secrets", "network.stream", "network"]
        },
        "contributes": { "views": [{ "id": DB_VIEW }] }
    });
    let session = HostViewSession::semantic(
        &service.workers,
        "com.example.db",
        HostViewLaunch {
            root: dir.path().into(),
            entry,
            storage_dir: data,
            view_id: DB_VIEW.into(),
            instance_id: "main".into(),
            params: Json::Null,
        },
        manifest,
    )
    .unwrap();

    // 1. Localhost HTTP request MUST arrive with ask == true; host denies it.
    let req1 = tokio::time::timeout(Duration::from_secs(5), host_rx.recv())
        .await
        .expect("expected localhost HTTP prompt")
        .expect("channel closed");
    assert_eq!(req1.method, "network.request");
    assert!(req1.ask, "localhost HTTP must require confirmation");
    req1.deny();

    // 2. Localhost byte stream connect MUST arrive with ask == true; host approves & connects.
    let req2 = tokio::time::timeout(Duration::from_secs(5), host_rx.recv())
        .await
        .expect("expected localhost stream prompt")
        .expect("channel closed");
    assert_eq!(req2.method, "network.stream.connect");
    assert!(req2.ask, "localhost byte stream must require confirmation");
    let opened = broker
        .connect_direct(
            &req2.plugin_id,
            req2.runtime_id,
            &req2.args[0],
            true,
            req2.cancellation.clone(),
        )
        .await
        .unwrap();
    req2.respond(Ok(Some(json!({
        "handleId": opened.handle_id,
        "endpoint": opened.endpoint,
        "windowBytes": opened.window_bytes,
    }))));

    let update = tokio::time::timeout(Duration::from_secs(10), session.updates().recv())
        .await
        .expect("timed out waiting for plugin frame")
        .expect("updates closed");
    match update {
        HostViewUpdate::Semantic(tree) => {
            assert_eq!(tree.node("ok").unwrap().text, "524288");
        }
        HostViewUpdate::Failed(err) => panic!("plugin failed: {err}"),
    }
    assert_eq!(broker.active_count(), 0);
}
