use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

#[::core::prelude::v1::test]
fn codex_manifest_only_for_partial_openai_gateway_catalogs() {
    let url = "https://example.test/v1/models?tenant=demo&format=old&format=legacy";
    let mut payload =
        json!({"data":[{"id":"demo","object":"model","type":"model","display_name":"Demo"}]});
    let target =
        |style, data: &Value| supplemental_url(style, url, data, &parse_fetched_models(data));
    assert_eq!(
        target(ProviderStyle::OpenAi, &payload).as_deref(),
        Some("https://example.test/v1/models?tenant=demo&format=codex")
    );
    assert!(target(ProviderStyle::Anthropic, &payload).is_none());
    assert!(target(ProviderStyle::Google, &payload).is_none());
    payload["data"][0]["context_window"] = json!(64000);
    assert!(target(ProviderStyle::OpenAi, &payload).is_none());
    assert!(target(
        ProviderStyle::OpenAi,
        &json!({"data":[{"id":"demo","object":"model"}]})
    )
    .is_none());
}

#[::core::prelude::v1::test]
fn real_get_enriches_only_missing_limits_and_optional_errors_keep_the_list() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        for (status,extra,expected) in [
            (200,r#"{"models":[{"slug":"demo","display_name":"Changed","context_window":128000},{"slug":"fixed","context_window":256000},{"slug":"extra","context_window":131072}]}"#,Some(128000)),
            (404,"unsupported",None),
            (200,"bad-json",None),
            (200,r#"{"data":[{"slug":"demo","context_window":10000}]}"#,None),
        ] {
            let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base=format!("http://{}/v1/models?tenant=demo",listener.local_addr().unwrap());
            let server=tokio::spawn(async move {
                let first=r#"{"data":[{"id":"demo","object":"model","type":"model","display_name":"Demo","name":"Primary"},{"id":"fixed","context_length":64000}]}"#;
                for (suffix,code,body) in [("",200,first),("&format=codex",status,extra)] {
                    let (socket,_)=listener.accept().await.unwrap();
                    let mut reader=BufReader::new(socket);
                    let mut head=String::new();
                    while !head.ends_with("\r\n\r\n") {
                        assert!(reader.read_line(&mut head).await.unwrap()>0);
                    }
                    assert!(head.starts_with(&format!("GET /v1/models?tenant=demo{suffix} ")));
                    assert!(head.contains("X-Example: fixture"));
                    let reply=format!("HTTP/1.1 {code} Fixture\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len());
                    reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
                }
            });
            let rows=fetch_discovered_models(base,BTreeMap::from([("X-Example".into(),"fixture".into())]),ProviderStyle::OpenAi,false).await.unwrap();
            tokio::time::timeout(Duration::from_secs(3),server).await.unwrap().unwrap();
            assert_eq!(rows.len(),2);
            assert_eq!(rows[0].id,"demo");
            assert_eq!(rows[0].name.as_deref(),Some("Primary"));
            assert_eq!(rows[0].context_window,expected);
            assert_eq!(rows[1].context_window,Some(64000));
        }
    });
}
