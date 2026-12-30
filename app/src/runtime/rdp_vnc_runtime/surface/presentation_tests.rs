use super::*;
use crate::runtime::rdp_vnc_runtime::RgbaFrame;
use bytes::Bytes;

fn band(y: u32, red: u8) -> Event {
    Event::Frame(RgbaFrame {
        width: 32,
        height: 6,
        dirty_rect: Some((0, y, 32, 1)),
        pixels: Bytes::from([red, 20, 40, 255].repeat(32)),
        jpeg_passthrough: None,
    })
}

fn assert_complete(update: Option<Update>, red: u8) {
    let Some(Update::Paint(surface)) = update else {
        panic!("missing screen")
    };
    assert_eq!(
        surface.capture().as_bytes(0).unwrap(),
        [40, 20, red, 255].repeat(32 * 6)
    );
}

#[tokio::test]
async fn slow_vnc_batch_stays_hidden_until_end_and_discards_truncation() {
    let (tx, rx) = async_channel::unbounded();
    let mut p = Presenter::default();
    tx.try_send(Event::FrameBegin).unwrap();
    tx.try_send(band(0, 80)).unwrap();
    // A slow first rectangle must not trigger either the idle or hard deadline.
    let mut paint = Box::pin(p.next(&rx, || false));
    assert!(tokio::time::timeout(MAX_BURST * 2, &mut paint)
        .await
        .is_err());
    for y in 1..6 {
        tx.try_send(band(y, 80)).unwrap();
    }
    tx.try_send(Event::Cursor(Default::default())).unwrap();
    tx.try_send(Event::FrameEnd).unwrap();
    assert!(matches!(paint.await, Some(Update::Event(Event::Cursor(_)))));
    assert_complete(p.next(&rx, || false).await, 80);

    tx.try_send(Event::FrameBegin).unwrap();
    tx.try_send(band(0, 170)).unwrap();
    tx.try_send(Event::Error("connection lost".into())).unwrap();
    assert!(matches!(
        p.next(&rx, || false).await,
        Some(Update::Event(Event::Error(_)))
    ));
    assert!(!p.changed && p.surface.dirty.is_empty());
}

#[tokio::test]
async fn idle_rdp_waits_for_adjacent_bands_even_with_audio() {
    let (tx, rx) = async_channel::unbounded();
    let mut p = Presenter::default();
    for red in [10, 60] {
        tx.try_send(band(0, red)).unwrap();
        tx.try_send(Event::Audio(Bytes::new())).unwrap();
        assert!(matches!(
            p.next(&rx, || false).await,
            Some(Update::Event(Event::Audio(_)))
        ));
        for y in 1..6 {
            tx.try_send(band(y, red)).unwrap();
        }
        assert_complete(
            tokio::time::timeout(Duration::from_secs(1), p.next(&rx, || false))
                .await
                .unwrap(),
            red,
        );
        tokio::time::sleep(MAX_BURST).await;
    }
}

#[tokio::test]
async fn scrolling_keeps_successive_sweeps_separate() {
    let (tx, rx) = async_channel::unbounded();
    let mut p = Presenter::default();
    for red in 0..100 {
        for y in 0..6 {
            tx.try_send(band(y, red)).unwrap();
        }
    }
    tx.close();
    for red in 0..100 {
        assert_complete(p.next(&rx, || false).await, red);
    }
    assert!(p.next(&rx, || false).await.is_none());
}

#[test]
fn rdp_deadlines_follow_activity_without_postponing_forever() {
    let start = Instant::now();
    let mut burst = Burst::new(start, start, 0);
    for ms in (0..=48).step_by(2) {
        let now = start + Duration::from_millis(ms);
        burst.extend(now, 0, 1, false);
        assert_eq!(burst.deadline, (now + QUIET).min(start + MAX_BURST));
    }
    let mut bg = Burst::new(start, start + BACKGROUND, 0);
    bg.extend(start + QUIET, 0, 1, true);
    assert_eq!(bg.deadline, start + BACKGROUND);
}

#[test]
fn six_wide_bands_five_ms_apart_fit_one_paint_after_idle() {
    let start = Instant::now();
    let mut burst = Burst::new(start, start, 0);
    for i in 0..6 {
        let now = start + Duration::from_millis(i * 5);
        if i > 0 {
            assert!(now < burst.deadline);
        }
        burst.extend(now, i as u32 * 180, 180, i < 5);
    }
    assert_eq!(burst.deadline, start + Duration::from_millis(30));
}

#[test]
fn adaptive_scroll_handles_slow_links_and_still_bounds_latency() {
    for gap in [1, 3, 5, 7, 9, 14, 16] {
        let start = Instant::now();
        let mut burst = Burst::new(start, start, 0);
        for i in 0..6 {
            let now = start + Duration::from_millis(i * gap);
            if i > 0 {
                assert!(now < burst.deadline, "early paint at gap {gap}, band {i}");
            }
            burst.extend(now, i as u32 * 180, 180, i < 5);
        }
        assert!(burst.deadline <= start + MAX_SWEEP);
        assert!(burst.deadline <= start + Duration::from_millis(gap * 5) + QUIET);
    }
    let start = Instant::now();
    let mut burst = Burst::new(start, start, 0);
    for y in 0..64 {
        burst.extend(start + Duration::from_millis(y * 10), y as u32, 1, true);
    }
    assert!(burst.deadline <= start + MAX_SWEEP);
    let mut cursor = Burst::new(start, start, 0);
    cursor.extend(start, 0, 16, false);
    assert_eq!(cursor.deadline, start + QUIET);
}
