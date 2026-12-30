//! Exercise New Key and the per-type editors. Verify writes outside the plugin.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};

fn integer(reader: &mut BufReader<TcpStream>, command: &str) -> i64 {
    write!(reader.get_mut(), "{command}\r\n").unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    line.trim().strip_prefix(':').unwrap().parse().unwrap()
}

fn input(page: &mut Live<'_>, placeholder: &str, value: &str) {
    page.change("Input", |n| n.props["placeholder"] == placeholder, value);
}

// GPUI retains the last painted bounds for a repeated debug selector.
// Identify the bottom row from the rendered order, including unordered sets.
fn delete_row(page: &mut Live<'_>, reader: &mut BufReader<TcpStream>, kind: &str) {
    let (button, count) = match kind {
        "hash" => ("plugin-button-Delete", "HLEN"),
        "list" => ("plugin-button-LREM", "LLEN"),
        "set" => ("plugin-button-SREM", "SCARD"),
        "zset" => ("plugin-button-ZREM", "ZCARD"),
        "stream" => ("plugin-button-XDEL", "XLEN"),
        _ => unreachable!(),
    };
    let marker = |n: &Node| match n.text.as_str() {
        "杭州" | r#"{"city":"杭州"}"# => Some("杭州"),
        "seed" | r#"{"field1":"seed"}"# => Some("seed"),
        _ => None,
    };
    let rows = page.ui.read(|cx| {
        let tree = views::semantic_state(page.view, cx).unwrap();
        nodes(&tree)
            .into_iter()
            .filter_map(marker)
            .collect::<Vec<_>>()
    });
    // nodes() visits siblings from last to first.
    assert_eq!(rows.len(), 2, "{kind}: {rows:?}");
    let [removed, kept] = [rows[0], rows[1]];
    assert_ne!(removed, kept);
    let rect = page.ui.debug_bounds(button).unwrap();
    assert!(
        rect.top()
            > page
                .ui
                .debug_bounds("plugin-button-Set TTL")
                .unwrap()
                .bottom()
    );
    click(page.ui, button);
    page.wait("only the other row remains", |all| {
        all.iter().filter_map(|n| marker(n)).eq([kept])
    });
    assert_eq!(integer(reader, &format!("{count} gpui_sample")), 1);
    match kind {
        "hash" => {
            let field = if kept == "seed" { "field1" } else { "city" };
            assert_eq!(
                cycles::read_bulk(reader, &format!("HGET gpui_sample {field}")),
                kept
            );
        }
        "list" => assert_eq!(cycles::read_bulk(reader, "LINDEX gpui_sample 0"), kept),
        "set" => assert_eq!(integer(reader, &format!("SISMEMBER gpui_sample {kept}")), 1),
        "zset" => assert_eq!(
            cycles::read_bulk(reader, &format!("ZSCORE gpui_sample {kept}")),
            if kept == "seed" { "1" } else { "-2.5" }
        ),
        "stream" => check_stream(reader, kept),
        _ => unreachable!(),
    }
    eprintln!("redis row {kind}: removed {removed}, kept {kept}, independent readback verified");
}

fn delete_key(page: &mut Live<'_>) {
    // In the V1 header after Persist, Delete follows Set TTL with a 6px gap.
    // A label-only click would hit the remaining hash field instead.
    let ttl = page.ui.debug_bounds("plugin-button-Set TTL").unwrap();
    let target = point(ttl.right() + px(20.), ttl.center().y);
    page.ui
        .simulate_mouse_move(target, None, Modifiers::default());
    page.ui.simulate_click(target, Modifiers::default());
}

fn check_stream(reader: &mut BufReader<TcpStream>, value: &str) {
    // RESP2: one entry containing an ID and one field/value pair.
    write!(reader.get_mut(), "XREVRANGE gpui_sample + - COUNT 1\r\n").unwrap();
    let mut header = [0; 8];
    std::io::Read::read_exact(reader, &mut header).unwrap();
    assert_eq!(&header, b"*1\r\n*2\r\n");
    assert!(cycles::bulk_reply(reader).contains('-'));
    std::io::Read::read_exact(reader, &mut header[..4]).unwrap();
    assert_eq!(&header[..4], b"*2\r\n");
    assert_eq!(
        cycles::bulk_reply(reader),
        if value == "seed" { "field1" } else { "city" }
    );
    assert_eq!(cycles::bulk_reply(reader), value);
}

pub(super) fn run(page: &mut Live<'_>, port: u16) {
    let socket = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(socket);
    let mut previous = "string";
    for (kind, action, message) in [
        ("hash", "plugin-button-HSET", "Saved hash field"),
        ("list", "plugin-button-LPUSH", "Prepended to list"),
        ("set", "plugin-button-SADD", "Added member"),
        ("zset", "plugin-button-ZADD", "Updated sorted set"),
        ("stream", "plugin-button-XADD *", "Appended stream entry"),
    ] {
        click(page.ui, "plugin-button-New Key");
        page.text("Create");
        page.change("Select", |n| n.props["value"] == previous, kind);
        previous = kind;
        input(page, "namespace:key", KEY);
        input(page, "value", "seed");
        input(page, "TTL (s)", "600");
        click(page.ui, "plugin-button-Create");
        page.text("Persist");
        assert!((550..=600).contains(&integer(&mut reader, "TTL gpui_sample")));
        input(page, "TTL (s)", "120");
        click(page.ui, "plugin-button-Set TTL");
        page.wait("updated TTL value", |all| {
            all.iter()
                .any(|n| n.text.starts_with("TTL: 1m ") || n.text == "TTL: 2m 0s")
        });
        assert!((90..=120).contains(&integer(&mut reader, "TTL gpui_sample")));
        click(page.ui, "plugin-button-Persist");
        page.text("TTL: ∞");
        assert_eq!(integer(&mut reader, "TTL gpui_sample"), -1);

        match kind {
            "hash" | "stream" => {
                input(page, "field", "city");
                input(page, "value", "杭州");
            }
            "list" => input(page, "new element", "杭州"),
            _ => {
                if kind == "zset" {
                    input(page, "score", "-2.5");
                }
                input(page, "member", "杭州");
            }
        }
        click(page.ui, action);
        page.text(message);
        match kind {
            "hash" => assert_eq!(
                cycles::read_bulk(&mut reader, "HGET gpui_sample city"),
                "杭州"
            ),
            "list" => {
                assert_eq!(
                    cycles::read_bulk(&mut reader, "LINDEX gpui_sample 0"),
                    "杭州"
                );
                assert_eq!(
                    cycles::read_bulk(&mut reader, "LINDEX gpui_sample 1"),
                    "seed"
                );
            }
            "set" => assert_eq!(integer(&mut reader, "SISMEMBER gpui_sample 杭州"), 1),
            "zset" => assert_eq!(
                cycles::read_bulk(&mut reader, "ZSCORE gpui_sample 杭州"),
                "-2.5"
            ),
            "stream" => {
                assert_eq!(integer(&mut reader, "XLEN gpui_sample"), 2);
                check_stream(&mut reader, "杭州");
            }
            _ => unreachable!(),
        }
        delete_row(page, &mut reader, kind);
        delete_key(page);
        page.text("No keys matched");
        assert_eq!(integer(&mut reader, "EXISTS gpui_sample"), 0);
        eprintln!("redis collection {kind}: TTL 600 -> 120 -> persistent, {action}, readback and delete verified");
    }
}
