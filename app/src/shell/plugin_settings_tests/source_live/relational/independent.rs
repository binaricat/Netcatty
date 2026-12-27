//! Read the disposable server directly, outside the original plugin and its
//! host transport. Never follow a server-provided URL, proxy or redirect.
use super::*;
use std::time::Duration;

pub(super) fn readback(page: &Live<'_>, engine: &str, expected: Value) {
    let port: u16 = page
        .endpoint
        .strip_prefix("tcp://127.0.0.1:")
        .unwrap()
        .parse()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let handle = page.ui.read(|cx| TokioRuntime::handle(cx));
    handle.block_on(async {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap();
        let request = match engine {
            "clickhouse" => client
                .post(&base)
                .header("X-ClickHouse-User", "probe")
                .header("X-ClickHouse-Key", page.secret)
                .body("SELECT id,title FROM probe.gpui_sample ORDER BY id FORMAT JSONCompact"),
            "databend" => client
                .post(format!("{base}/v1/query"))
                .basic_auth("probe", Some(page.secret))
                .json(&json!({
                    "sql":"SELECT id,title FROM default.gpui_sample ORDER BY id",
                    "pagination":{"wait_time_secs":5}
                })),
            _ => unreachable!(),
        };
        let reply = request
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        if engine == "databend" {
            let id = reply["id"].as_str().unwrap();
            assert!(!id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit()));
            let path = format!("/v1/query/{id}/final");
            client
                .get(format!("{base}{path}"))
                .basic_auth("probe", Some(page.secret))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
            assert_eq!(reply["state"], "Succeeded");
            assert_eq!(
                reply["next_uri"], path,
                "expected complete result in one page"
            );
        }
        assert_eq!(reply["data"], expected);
        eprintln!("independent table read: {expected}");
    });
}
