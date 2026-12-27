//! Mounted capacity shared by the system overview and terminal toolbar.
use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MountedDiskInfo {
    pub mount_point: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub percent: f32,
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
    let mut capacity_groups: HashMap<String, (f64, f64)> = HashMap::new();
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
        let entry = capacity_groups.entry(identity).or_insert((0.0, 0.0));
        entry.0 = entry.0.max(disk.used_gb);
        entry.1 = entry.1.max(disk.total_gb);
    }

    let mut used_gb = 0.0f64;
    let mut total_gb = 0.0f64;
    for (u, t) in capacity_groups.values() {
        used_gb += *u;
        total_gb += *t;
    }
    if total_gb <= 0.0 {
        return None;
    }
    Some(AggregatedDiskUsage {
        used_gb,
        total_gb,
        percent: ((used_gb / total_gb) * 100.0).clamp(0.0, 100.0) as f32,
    })
}

/// Both collectors emit mount:used:total:percent[:fs=type:capacityKey].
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
            let percent = fields[3]
                .parse::<f32>()
                .ok()
                .filter(|p| p.is_finite())
                .unwrap_or_else(|| ((used_gb / total_gb) * 100.0).round() as f32);
            let metadata = fields[4..].join(":").trim().to_string();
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
                capacity_key,
                filesystem_type,
            });
        }
    }
    disks
}
