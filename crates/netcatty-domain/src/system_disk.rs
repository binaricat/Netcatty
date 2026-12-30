//! Mounted capacity shared by the system overview and terminal toolbar.
use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MountedDiskInfo {
    pub mount_point: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub percent: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_gb: Option<f64>,
    pub capacity_key: Option<String>,
    pub filesystem_type: Option<String>,
}

fn is_network_or_fuse_capacity_key(capacity_key: Option<&str>) -> bool {
    let Some(raw) = capacity_key.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let lower = raw.to_ascii_lowercase();
    if lower == "fuse"
        || lower.starts_with("fuse.")
        || lower == "/dev/fuse"
        || lower.ends_with("/fuse")
        || lower == "rclone"
        || lower.starts_with("rclone:")
        || lower.contains("clouddrive")
        || lower.starts_with("//")
    {
        return true;
    }
    if !lower.starts_with("apfs:")
        && !lower.starts_with("overlay:")
        && !lower.starts_with("overlayfs:")
    {
        static REMOTE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"^([a-z0-9._-]+|\[[0-9a-f:]+(%[a-z0-9._-]+)?\]):/").unwrap()
        });
        if REMOTE.is_match(&lower) {
            return true;
        }
    }
    matches!(
        lower.as_str(),
        "sshfs"
            | "s3fs"
            | "gcsfuse"
            | "mergerfs"
            | "unionfs"
            | "unionfs-fuse"
            | "ceph"
            | "ceph-fuse"
            | "cephfs"
            | "gluster"
            | "glusterfs"
            | "ufs"
    )
}

fn is_network_or_fuse_filesystem_type(filesystem_type: Option<&str>) -> bool {
    let Some(raw) = filesystem_type.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let lower = raw.to_ascii_lowercase();
    if lower.contains("clouddrive") {
        return true;
    }
    matches!(
        lower.as_str(),
        "fuse"
            | "rclone"
            | "sshfs"
            | "s3fs"
            | "gcsfuse"
            | "mergerfs"
            | "unionfs"
            | "unionfs-fuse"
            | "nfs"
            | "nfs4"
            | "cifs"
            | "smb"
            | "smb3"
            | "smbfs"
            | "afs"
            | "ceph"
            | "cephfs"
            | "glusterfs"
            | "fuse.rclone"
            | "fuse.sshfs"
            | "fuse.s3fs"
            | "fuse.gcsfuse"
            | "fuse.ufs"
            | "fuse.mergerfs"
            | "fuse.unionfs"
            | "fuse.unionfs-fuse"
            | "fuse.ceph"
            | "fuse.ceph-fuse"
            | "fuse.cephfs"
            | "fuse.glusterfs"
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AggregatedDiskUsage {
    pub used_gb: f64,
    pub total_gb: f64,
    pub percent: f32,
}

pub fn aggregate_mounted_disk_usage(disks: &[MountedDiskInfo]) -> Option<AggregatedDiskUsage> {
    #[derive(Default)]
    struct Capacity {
        used: f64,
        total: f64,
        available: Option<f64>,
        percent: Option<f32>,
    }
    let mut capacity_groups: HashMap<String, Capacity> = HashMap::new();
    for disk in disks {
        if !disk.used_gb.is_finite()
            || !disk.total_gb.is_finite()
            || disk.used_gb < 0.0
            || disk.total_gb <= 0.0
        {
            continue;
        }
        let fs_type = disk
            .filesystem_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "-");
        let skip = match fs_type {
            Some(ft) => is_network_or_fuse_filesystem_type(Some(ft)),
            None => is_network_or_fuse_capacity_key(disk.capacity_key.as_deref()),
        };
        if skip {
            continue;
        }
        let identity = disk
            .capacity_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("mount:{}", disk.mount_point));
        let group = capacity_groups.entry(identity).or_default();
        group.total = group.total.max(disk.total_gb);
        let available = disk.available_gb.filter(|v| v.is_finite() && *v >= 0.);
        let percent = disk.percent.is_finite().then_some(disk.percent);
        // Keep availability and percentage from the same mount as peak usage.
        if disk.used_gb > group.used {
            group.used = disk.used_gb;
            group.available = available;
            group.percent = percent;
        } else if disk.used_gb == group.used {
            group.available = group.available.or(available);
            group.percent = group.percent.or(percent);
        }
    }

    let mut used_gb = 0.;
    let mut total_gb = 0.;
    let mut usable_gb = 0.;
    for group in capacity_groups.values() {
        used_gb += group.used;
        total_gb += group.total;
        usable_gb += group
            .available
            .map(|a| group.used + a)
            .filter(|v| *v > 0.)
            .unwrap_or(group.total);
    }
    if total_gb <= 0. {
        return None;
    }
    let reported = if capacity_groups.len() == 1 {
        capacity_groups.values().next()?.percent
    } else {
        None
    };
    Some(AggregatedDiskUsage {
        used_gb,
        total_gb,
        percent: reported
            .unwrap_or_else(|| (used_gb / usable_gb * 100.) as f32)
            .clamp(0., 100.),
    })
}

/// Both collectors emit mount:used:total:percent[:available][:fs=type:capacityKey].
pub fn parse_mounts(val: &str) -> Vec<MountedDiskInfo> {
    let mut disks = Vec::new();
    for entry in val.trim().split(',') {
        let fields: Vec<&str> = entry.split(':').collect();
        if fields.len() >= 4 {
            let mount_point = fields[0].to_string();
            let used_gb = fields[1].parse::<f64>().unwrap_or(f64::NAN);
            let total_gb = fields[2].parse::<f64>().unwrap_or(f64::NAN);
            if !used_gb.is_finite() || !total_gb.is_finite() || total_gb <= 0.0 {
                continue;
            }
            // Electron added availability before metadata. Legacy capacity
            // keys can contain colons (for example apfs:/dev/disk1).
            let available = fields
                .get(4)
                .filter(|_| fields.len() >= 6)
                .and_then(|v| v.parse::<f64>().ok());
            let available_gb = available.filter(|v| v.is_finite() && *v >= 0.);
            let usable = available_gb
                .map(|a| used_gb + a)
                .filter(|v| *v > 0.)
                .unwrap_or(total_gb);
            let percent = fields[3]
                .parse::<f32>()
                .ok()
                .filter(|p| p.is_finite())
                .unwrap_or_else(|| (used_gb / usable * 100.0) as f32);
            let metadata = fields[4 + usize::from(available.is_some())..]
                .join(":")
                .trim()
                .to_string();
            let (filesystem_type, capacity_key) = if let Some(rest) = metadata.strip_prefix("fs=") {
                if let Some((fs, key)) = rest.split_once(':') {
                    (
                        (!fs.trim().is_empty()).then(|| fs.trim().to_string()),
                        (!key.trim().is_empty()).then(|| key.trim().to_string()),
                    )
                } else {
                    (None, (!metadata.is_empty()).then_some(metadata))
                }
            } else {
                (None, (!metadata.is_empty()).then_some(metadata))
            };
            disks.push(MountedDiskInfo {
                mount_point,
                used_gb,
                total_gb,
                percent,
                available_gb,
                capacity_key,
                filesystem_type,
            });
        }
    }
    disks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_reserved_blocks_and_legacy_samples() {
        let disks = parse_mounts("/:81:100:86:14:fs=ext4:/dev/a");
        assert_eq!(disks[0].capacity_key.as_deref(), Some("/dev/a"));
        assert_eq!(disks[0].filesystem_type.as_deref(), Some("ext4"));
        assert_eq!(aggregate_mounted_disk_usage(&disks).unwrap().percent, 86.);
        let old = parse_mounts("/:81:100:86:apfs:/dev/disk1");
        assert_eq!(old[0].capacity_key.as_deref(), Some("apfs:/dev/disk1"));
        assert_eq!(aggregate_mounted_disk_usage(&old).unwrap().percent, 86.);
        let missing = parse_mounts("/:81:100::14:/dev/a");
        assert!((aggregate_mounted_disk_usage(&missing).unwrap().percent - 85.26316).abs() < 0.001);
    }

    #[test]
    fn disk_deduplication_uses_availability_of_peak_usage_mount() {
        let mut disks = parse_mounts(
            "/:10:105:10:90:a,/bind:81:100:86:14:a,/data:9:25:36:b,/remote:1:1:100:fs=nfs:box:/data",
        );
        for _ in 0..2 {
            let usage = aggregate_mounted_disk_usage(&disks).unwrap();
            assert_eq!(
                (usage.used_gb, usage.total_gb, usage.percent),
                (90., 130., 75.)
            );
            disks.reverse();
        }
    }
}
