use super::{
    tests::{sample_synced_file, spawn_mock_http_server},
    *,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn fixture(base: String, path: &str) -> WebDavSyncProvider {
    WebDavSyncProvider::new(
        base,
        path.into(),
        Some("fixture".into()),
        Some(" fixture-password ".into()),
    )
    .unwrap()
    .with_digest(true)
}

#[tokio::test]
async fn webdav_digest_replaces_stale_nonce_and_signs_exact_path() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let base = spawn_mock_http_server(move |method, path, headers, _| {
        let index = counter.fetch_add(1, Ordering::SeqCst);
        let auth = headers.get("authorization").map(String::as_str).unwrap_or_default();
        assert_eq!(path,"/a%20b.json?file=1");
        if index == 0 {
            assert!(auth.is_empty());
        } else {
            assert!(auth.starts_with("Digest "));
            assert!(auth.contains("uri=\"/a%20b.json?file=1\""));
            assert!(!auth.contains("fixture-password"));
        }
        if index >= 2 {
            assert!(auth.contains("nonce=\"new\""));
            assert!(auth.contains(if index == 2 { "nc=00000001" } else { "nc=00000002" }));
            assert_eq!(method, if index==2 { "PROPFIND" } else { "GET" });
            return (404, vec![], vec![]);
        }
        let next = if index == 0 { "nonce=\"first\"" } else { "nonce=\"new\", stale=true" };
        (401, vec![("WWW-Authenticate".into(),format!("Basic realm=\"alt\", Digest realm=\"a,b\", {next}, qop=\"auth\", algorithm=SHA-256"))],vec![])
    }).await;
    let provider = fixture(base, "a b.json?file=1");
    provider.test_connection().await.unwrap();
    assert!(provider.pull().await.unwrap().is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn webdav_digest_never_falls_back_or_sends_unsigned_mutations() {
    for challenge in [
        "Basic realm=\"a\"",
        "Digest realm=\"a\", nonce=\"n\", qop=\"auth\"",
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let base = spawn_mock_http_server(move |method, _, headers, _| {
            let index = counter.fetch_add(1, Ordering::SeqCst);
            if index == 0 {
                assert_eq!(method, "HEAD");
                assert!(!headers.contains_key("authorization"));
            } else {
                assert_eq!(method, "DELETE");
                assert!(headers["authorization"].starts_with("Digest "));
            }
            (
                401,
                vec![("WWW-Authenticate".into(), challenge.into())],
                vec![],
            )
        })
        .await;
        let provider = fixture(base.clone(), "vault");
        let basic =
            WebDavSyncProvider::new(base, "vault".into(), Some("fixture".into()), None).unwrap();
        assert_ne!(provider.webdav_review_id(), basic.webdav_review_id());
        assert!(matches!(
            provider.delete("vault").await,
            Err(TransportError::Auth(_))
        ));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            if challenge.starts_with("Basic") { 1 } else { 2 }
        );
    }
}

#[tokio::test]
#[ignore = "Requires isolated localhost DAV server with Digest realm Netcatty and fixture credentials"]
async fn webdav_digest_local_roundtrip() {
    let port: u16 = std::env::var("NETCATTY_TEST_DIGEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let name = format!("netcatty-{}.json", uuid::Uuid::new_v4());
    let dav = fixture(base.clone(), &name);
    dav.test_connection().await.unwrap();
    let (old, absent) = dav.pull_for_write().await.unwrap();
    assert!(old.is_none());
    dav.push_checked(&sample_synced_file(1, "first"), absent.as_ref())
        .await
        .unwrap();
    let reopened = fixture(base, &name);
    reopened.test_connection().await.unwrap();
    assert_eq!(reopened.list().await.unwrap().len(), 1);
    let (file, existing) = reopened.pull_for_write().await.unwrap();
    assert_eq!(file.unwrap().payload, "first");
    reopened
        .push_checked(&sample_synced_file(2, "second"), existing.as_ref())
        .await
        .unwrap();
    assert_eq!(
        dav.pull_verified().await.unwrap().unwrap().payload,
        "second"
    );
    reopened.delete(&name).await.unwrap();
    assert!(dav.pull_verified().await.unwrap().is_none());
}
