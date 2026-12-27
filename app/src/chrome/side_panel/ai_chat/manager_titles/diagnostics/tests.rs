use super::*;
use std::fs;

#[test]
fn metadata_rejects_unknown_reasons_and_ignores_private_error_content() {
    let mut observation = Observation::new(1);
    observation.failed("provider echoed API token=429 secret and HTTP 401");
    observation.usage(1_000_001);
    observation.budget = Some(100_001);
    observation.estimate = Some(0);
    assert!(observation
        .result(Status::Failed("provider secret"), 0)
        .is_none());
    assert!(observation
        .result(Status::Skipped("provider secret"), 0)
        .is_none());
    assert!(observation.result(Status::Updated, 3).is_none());
    assert!(observation.result(Status::Running, 0).is_none());
    assert!(Observation::new(0).result(Status::Unchanged, 0).is_none());
    let event = observation
        .result(Status::Failed("requestFailed"), 0)
        .unwrap();
    for key in [
        "statusCode",
        "inputTokens",
        "maxOutputTokens",
        "estimatedInputTokens",
    ] {
        assert!(event.get(key).is_none());
    }
    observation.failed("channel/io error: AI HTTP 429 Too Many Requests: API token=12345");
    let event = observation
        .result(Status::Failed("rateLimited"), 1)
        .unwrap();
    assert_eq!(event["statusCode"], 429);
    assert_eq!(event["reason"], "rateLimited");
    assert!(!event.to_string().contains("token"));
}

#[test]
fn rotates_one_previous_file_and_tolerates_unwritable_destinations() {
    let root = tempfile::tempdir().unwrap();
    let append = |line: &str| writer::append(root.path(), line, 6);
    let dir = root.path().join("diagnostics");
    let file = dir.join(writer::FILE);
    let prev = dir.join(format!("{}.1", writer::FILE));
    fs::write(&dir, "preserve").unwrap();
    assert!(append("11\n").is_err());
    assert_eq!(fs::read_to_string(&dir).unwrap(), "preserve");
    fs::remove_file(&dir).unwrap();
    assert!(append("1234567").is_err());
    append("11\n").unwrap();
    append("22\n").unwrap();
    assert!(!prev.exists());
    append("33\n").unwrap();
    assert_eq!(fs::read_to_string(&prev).unwrap(), "11\n22\n");
    append("444\n").unwrap();
    assert_eq!(fs::read_to_string(&prev).unwrap(), "33\n");
    assert_eq!(fs::read_to_string(&file).unwrap(), "444\n");
}

#[cfg(unix)]
#[test]
fn diagnostics_wont_write_through_links_or_shared_files() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let path = root.path().join("diagnostics");
    let target = other.path().join(writer::FILE);
    let file = path.join(writer::FILE);
    fs::write(&target, "preserve").unwrap();
    symlink(other.path(), &path).unwrap();
    assert!(writer::append(root.path(), "hello\n", 500).is_err());
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    symlink(&target, &file).unwrap();
    assert!(writer::append(root.path(), "hello\n", 500).is_err());
    fs::remove_file(&file).unwrap();
    fs::hard_link(&target, &file).unwrap();
    assert!(writer::append(root.path(), "hello\n", 500).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "preserve");
}
