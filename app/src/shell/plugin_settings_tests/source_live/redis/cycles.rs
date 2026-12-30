//! Keep a single V1 tab and isolated test Redis alive across all cycles.
use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};

// This test-only observer uses the disposable fixture's random loopback
// port. Both CLIENT LIST and ECHO return bounded RESP bulk strings.
pub(super) fn read_bulk(observer: &mut BufReader<TcpStream>, command: &str) -> String {
    write!(observer.get_mut(), "{command}\r\n").unwrap();
    bulk_reply(observer)
}

pub(super) fn bulk_reply(observer: &mut BufReader<TcpStream>) -> String {
    let mut header = String::new();
    observer.read_line(&mut header).unwrap();
    let size: usize = header.trim().strip_prefix('$').unwrap().parse().unwrap();
    assert!(size < 16384);
    let mut buf = vec![0; size + 2];
    observer.read_exact(&mut buf).unwrap();
    assert_eq!(&buf[size..], b"\r\n");
    buf.truncate(size);
    String::from_utf8(buf).unwrap()
}

fn count(observer: &mut BufReader<TcpStream>, listeners: usize) {
    let rows = read_bulk(observer, "CLIENT LIST");
    // Ordinary workbench connection, observer, then the optional monitor.
    assert_eq!(rows.lines().count(), 2 + listeners);
    assert_eq!(
        rows.split_ascii_whitespace()
            .filter(|s| *s == "cmd=monitor")
            .count(),
        listeners
    );
}

pub(super) fn run(page: &mut Live<'_>, peers: impl Fn() -> usize, port: u16, rounds: usize) {
    click(page.ui, "plugin-button-CLI Console");
    click(page.ui, "plugin-button-Monitor");
    page.text("Stopped");
    let socket = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut observer = BufReader::new(socket);
    count(&mut observer, 0);
    for round in 1..=rounds {
        // The test window has no platform event loop. Drain transient
        // Foundation objects before sampling, as a normal UI turn would.
        #[cfg(target_os = "macos")]
        let active = objc2::rc::autoreleasepool(|_| toggle(page, &peers, &mut observer, round));
        #[cfg(not(target_os = "macos"))]
        let active = toggle(page, &peers, &mut observer, round);
        finish_input_cycle(page.ui, round);
        assert!(
            active.upgrade().is_none(),
            "active tree retained at round {round}"
        );
        eprintln!("redis cycle {round} server=1->0 host=2->1 tree=released");
    }
    drop(observer);
    click(page.ui, "plugin-button-Keys");
    click(page.ui, "plugin-button-CLI Console");
    page.text("redis:0> CLI");
}

fn toggle(
    page: &mut Live<'_>,
    peers: &impl Fn() -> usize,
    observer: &mut BufReader<TcpStream>,
    round: usize,
) -> std::sync::Weak<SemanticView> {
    click(page.ui, "plugin-button-Start MONITOR");
    page.text("Streaming");
    assert_eq!(peers(), 2);
    count(observer, 1);
    // Redis excludes CLIENT LIST from MONITOR. Wait for a unique
    // round trip instead, so a previous event cannot satisfy this test.
    let marker = format!("redis_cycle_{round}");
    assert_eq!(read_bulk(observer, &format!("ECHO {marker}")), marker);
    let signal = format!(r#""ECHO" "{marker}""#);
    page.wait("new monitor signal", |all| {
        all.iter().any(|n| n.text.contains(&signal))
    });
    let active = page
        .ui
        .read(|cx| Arc::downgrade(&views::semantic_state(page.view, cx).unwrap()));
    stop(page);
    assert_eq!(peers(), 1);
    count(observer, 0);
    // Discard the intentional log history before sampling a steady state.
    click(page.ui, "plugin-button-Clear");
    page.text("Click Start MONITOR to stream live commands.");

    active
}
