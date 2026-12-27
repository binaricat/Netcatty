/// Electron `formatFileSize` (`application/state/sftp/utils.ts`) for the file list's size column.
/// Zero bytes shows `--`, bytes show no decimals, larger units show two.
pub fn format_file_size(bytes: u64) -> String {
    if bytes == 0 {
        return "--".to_string();
    }
    const UNITS: [&str; 5] = ["Bytes", "KB", "MB", "GB", "TB"];
    let i = ((bytes as f64).ln() / 1024f64.ln()).floor() as usize;
    let i = i.min(UNITS.len() - 1);
    let size = bytes as f64 / 1024f64.powi(i as i32);
    if i == 0 {
        format!("{size:.0} {}", UNITS[i])
    } else {
        format!("{size:.2} {}", UNITS[i])
    }
}

/// Format byte sizes into human-readable units (`B`, `KB`, `MB`, `GB`).
pub fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

pub fn format_bytes(bytes: u64) -> String {
    format_bytes_in(bytes, &["B", "KB", "MB", "GB", "TB"])
}

pub fn format_transfer_bytes(bytes: u64) -> String {
    format_bytes_in(bytes, &["B", "KB", "MB", "GB"])
}

fn format_bytes_in(bytes: u64, units: &[&str]) -> String {
    let index = (bytes.checked_ilog2().unwrap_or(0) as usize / 10).min(units.len() - 1);
    if index == 0 {
        return format!("{bytes} B");
    }
    let unit = 1u64 << (10 * index);
    format_tenths(bytes, unit, units[index])
}

fn format_tenths(bytes: u64, unit: u64, suffix: &str) -> String {
    let tenths = (bytes as u128 * 10 + u128::from(unit / 2)) / u128::from(unit);
    format!("{}.{} {suffix}", tenths / 10, tenths % 10)
}

/// Format transfer throughput in bytes/sec.
pub fn format_speed(bytes_per_sec: u64) -> String {
    match bytes_per_sec {
        0 => String::new(),
        1..=1_048_575 => format_tenths(bytes_per_sec, 1024, "KB/s"),
        _ => format_tenths(bytes_per_sec, 1024 * 1024, "MB/s"),
    }
}

pub fn file_progress_summary(
    transferred: u64,
    total: u64,
    known_empty: bool,
    percent: u8,
    active: bool,
    speed: u64,
) -> String {
    let mut text = format_transfer_bytes(transferred);
    if total > 0 || (known_empty && transferred == 0) {
        text = format!("{text} / {} • {percent}%", format_transfer_bytes(total));
    }
    if active && speed > 0 {
        return format!("{} • {text}", format_speed(speed));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_distinguishes_unknown_empty_and_inactive_transfers() {
        assert_eq!(file_progress_summary(0, 0, false, 0, true, 0), "0 B");
        assert_eq!(file_progress_summary(0, 0, true, 0, true, 0), "0 B / 0 B • 0%");
        assert_eq!(file_progress_summary(9, 0, true, 0, false, 1280), "9 B");
        assert_eq!(
            file_progress_summary(1, 3, false, 33, true, 1280),
            "1.3 KB/s • 1 B / 3 B • 33%"
        );
    }

    #[test]
    fn speed_uses_the_unrounded_rate_to_choose_units() {
        assert_eq!(format_speed(0), "");
        assert_eq!(format_speed(999), "1.0 KB/s");
        assert_eq!(format_speed(1280), "1.3 KB/s");
        assert_eq!(format_speed(1_048_575), "1024.0 KB/s");
        assert_eq!(format_speed(1_048_576), "1.0 MB/s");
        assert_eq!(format_speed(1 << 30), "1024.0 MB/s");
    }

    #[test]
    fn transfer_bytes_match_the_electron_formatter() {
        assert_eq!(format_transfer_bytes(0), "0 B");
        assert_eq!(format_transfer_bytes(999), "999 B");
        assert_eq!(format_transfer_bytes(1024), "1.0 KB");
        assert_eq!(format_transfer_bytes(1280), "1.3 KB");
        assert_eq!(format_transfer_bytes(1 << 30), "1.0 GB");
        assert_eq!(format_transfer_bytes(1 << 40), "1024.0 GB");
        assert_eq!(format_transfer_bytes(268_435_456), "256.0 MB");
        assert_eq!(format_transfer_bytes(1_288_490_188), "1.2 GB");
    }

    #[test]
    fn tree_node_bytes_match_the_electron_formatter() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(268_435_456), "256.0 MB");
        assert_eq!(format_bytes(1_288_490_188), "1.2 GB");
        assert_eq!(format_bytes(1_099_511_627_776), "1.0 TB");
        assert_eq!(format_file_size(268_435_456), "256.00 MB");
        assert_eq!(format_file_size(999), "999 Bytes");
    }
}
