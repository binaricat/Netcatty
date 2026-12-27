use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;

#[test]
fn operations_are_bound_to_canonical_origins() {
    for (url, op) in [
        (
            "HTTPS://EXAMPLE.org:443/a?b=1",
            "network:https://example.org",
        ),
        ("http://example.org:80/", "network:http://example.org"),
        (
            "https://example.org:444/",
            "network:https://example.org:444",
        ),
        ("http://[::1]:8123/a", "network:http://[::1]:8123"),
    ] {
        assert_eq!(network_operation(&url::Url::parse(url).unwrap()), op);
    }
}

#[tokio::test]
async fn host_injects_once_replaces_authorization_and_never_follows_redirects() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let destination = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let response=format!("HTTP/1.1 302 Found\r\nLocation: http://{}/test\r\nSet-Cookie: test=private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",destination.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for expected in [
            "Bearer token-123".to_owned(),
            format!("Basic {}", STANDARD.encode("demo:token-123")),
        ] {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = Vec::new();
            while !req.ends_with(b"\r\n\r\n") && req.len() < 16384 {
                let byte = sock.read_u8().await.unwrap();
                req.push(byte);
            }
            let text = String::from_utf8(req).unwrap();
            let auth: Vec<_> = text
                .lines()
                .filter_map(|line| line.split_once(": "))
                .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, v)| v)
                .collect();
            assert_eq!(auth, [expected.as_str()]);
            sock.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let stop = CancellationToken::new();
    let leases = CredentialLeases::new(stop.clone());
    for basic in [false, true] {
        let lease = leases
            .issue(
                &format!("network:{origin}"),
                Zeroizing::new("token-123".into()),
                30000,
            )
            .unwrap();
        let mut params = json!({"url":format!("{origin}/request"),"credentialLease":lease,
            "headers":{"Authorization":"stale","AUTHORIZATION":"stale-2"},"timeoutMs":2000});
        if basic {
            params["authorization"] = json!({"scheme":"Basic","username":"demo"});
        }
        let response = execute_http_request_with_leases(&params, true, stop.clone(), Some(&leases))
            .await
            .unwrap();
        assert_eq!(response["status"], 302);
        assert!(response["headers"].get("set-cookie").is_none());
        assert!(!response.to_string().contains("token-123"));
        assert_eq!(
            execute_http_request_with_leases(&params, true, stop.clone(), Some(&leases))
                .await
                .unwrap_err(),
            "Network credential unavailable"
        );
    }
    timeout(Duration::from_secs(2), server)
        .await
        .unwrap()
        .unwrap();
    assert!(timeout(Duration::from_millis(50), destination.accept())
        .await
        .is_err());
}

#[tokio::test]
async fn reject_invalid_requests_before_redeeming_the_lease() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let origin = format!("http://{addr}");
    let op = format!("network:{origin}");
    let stop = CancellationToken::new();
    let leases = CredentialLeases::new(stop.clone());
    let lease = leases
        .issue(&op, Zeroizing::new("only-once".into()), 30000)
        .unwrap();
    for mut params in [
        json!({"url":format!("http://user:private@{addr}")}),
        json!({"url":format!("http://@{addr}")}),
        json!({"headers":{"hOsT":"other"}}),
        json!({"headers":{"Connection":"keep-alive"}}),
        json!({"headers":{"Proxy-Authorization":"private"}}),
        json!({"headers":{"X-Test":"private\r\nX-Bad: 1"}}),
        json!({"method":"POST","body":{"encoding":"base64","data":"!"}}),
        json!({"method":"GET","body":{"encoding":"utf8","data":"unsupported"}}),
        json!({"method":"CONNECT"}),
        json!({"authorization":{"scheme":"Digest"}}),
        json!({"authorization":{"scheme":"Basic","username":"private\n"}}),
        json!({"timeoutMs":0}),
    ] {
        if params.get("url").is_none() {
            params["url"] = json!(origin);
        }
        params["credentialLease"] = lease.clone();
        let error = execute_http_request_with_leases(&params, true, stop.clone(), Some(&leases))
            .await
            .unwrap_err();
        assert!(!error.contains("private"));
    }
    let params = json!({"url":origin,"credentialLease":lease});
    assert!(execute_http_request(&params, true, stop.clone())
        .await
        .is_err());
    assert!(
        execute_http_request_with_leases(&params, false, stop.clone(), Some(&leases))
            .await
            .is_err()
    );
    let mut forged = params.clone();
    forged["url"] = json!(format!("https://{addr}"));
    forged["credentialLease"]["operationId"] = json!(format!("network:https://{addr}"));
    assert_eq!(
        execute_http_request_with_leases(&forged, true, stop.clone(), Some(&leases))
            .await
            .unwrap_err(),
        "Network credential unavailable"
    );
    let other = CredentialLeases::new(stop.clone());
    assert_eq!(
        execute_http_request_with_leases(&params, true, stop.clone(), Some(&other))
            .await
            .unwrap_err(),
        "Network credential unavailable"
    );
    assert_eq!(
        leases.consume(&lease, &op).await.unwrap().as_str(),
        "only-once"
    );
    assert!(timeout(Duration::from_millis(50), listener.accept())
        .await
        .is_err());
}

#[tokio::test]
async fn cancellation_during_revalidation_never_dispatches() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let cancel = CancellationToken::new();
    let leases = CredentialLeases::new(CancellationToken::new());
    let (tx, rx) = tokio::sync::oneshot::channel();
    let lease = leases
        .defer(&format!("network:{origin}"), 30000, move |_| async move {
            let _ = tx.send(());
            std::future::pending().await
        })
        .unwrap();
    let params = json!({"url":origin,"credentialLease":lease});
    let request = execute_http_request_with_leases(&params, true, cancel.clone(), Some(&leases));
    let stop = async {
        rx.await.unwrap();
        cancel.cancel();
    };
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(request, stop)
    })
    .await
    .unwrap();
    assert_eq!(result.unwrap_err(), "HTTP request cancelled");
    assert!(timeout(Duration::from_millis(50), listener.accept())
        .await
        .is_err());
}
