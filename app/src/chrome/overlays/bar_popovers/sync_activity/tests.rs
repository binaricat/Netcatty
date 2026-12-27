use super::{Messages, time};

#[test]
fn toolbar_sync_time_boundaries() {
    let en = Messages::for_locale("en");
    let now = 5_000_000;
    assert_eq!(time(None, now, en), "Never");
    assert_eq!(time(Some(0), now, en), "Never");
    assert_eq!(time(Some(now - 59999), now, en), "Just now");
    assert_eq!(time(Some(now - 60000), now, en), "1m ago");
    assert_eq!(time(Some(now - 3599999), now, en), "59m ago");
    assert_eq!(
        time(Some(now - 3600000), now, en),
        chrono::DateTime::from_timestamp_millis(1400000)
            .unwrap()
            .with_timezone(&chrono::Local)
            .format("%Y%m%d %H%M")
            .to_string()
    );
}
