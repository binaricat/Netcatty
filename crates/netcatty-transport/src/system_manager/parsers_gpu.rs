use super::*;

pub fn parse_csv_number(raw: Option<&str>) -> Option<f64> {
    let text = raw?.trim();
    if text.is_empty() || text == "-" {
        return None;
    }
    let low = text.to_ascii_lowercase();
    if matches!(low.as_str(), "n/a" | "[n/a]" | "na" | "[na]" | "not supported") {
        return None;
    }
    let cleaned = text.replace([',', '%'], "");
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub fn extract_ascend_driver_version(text: &str) -> Option<String> {
    let re = Regex::new(r"(?i)\|\s*npu-smi\s+(\S+)\s+.*?Version:\s*(\S+)").unwrap();
    let cap = re.captures(text)?;
    let ver = cap
        .get(2)
        .or_else(|| cap.get(1))
        .map(|m| m.as_str().replace('|', "").trim().to_string())
        .unwrap_or_default();
    if ver.is_empty() { None } else { Some(ver) }
}

pub(super) fn apply_mem_pair(device: &mut AcceleratorDeviceInfo, used: &str, total: &str, aggregate: bool) {
    let used_n = parse_csv_number(Some(used));
    let total_n = parse_csv_number(Some(total));
    if used_n.is_none() && total_n.is_none() {
        return;
    }
    if aggregate {
        if let (Some(cur_u), Some(u)) = (device.memory_used_mb, used_n) {
            device.memory_used_mb = Some(cur_u + u);
            device.memory_total_mb =
                Some(device.memory_total_mb.unwrap_or(0.0) + total_n.unwrap_or(0.0));
            return;
        }
    }
    if let Some(u) = used_n {
        device.memory_used_mb = Some(u);
    }
    if let Some(t) = total_n {
        device.memory_total_mb = Some(t);
    }
}

pub(super) fn max_opt_f64(current: Option<f64>, next: Option<f64>) -> Option<f64> {
    match (current, next) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (None, Some(b)) => Some(b),
        (Some(a), None) => Some(a),
        (None, None) => None,
    }
}

pub fn parse_nvidia_devices(section_text: &str) -> Vec<AcceleratorDeviceInfo> {
    let mut devices = Vec::new();
    for line in section_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("__NC_") || trimmed.starts_with("device") {
            continue;
        }
        let fields: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        if fields.len() < 3 {
            continue;
        }
        let Ok(index) = fields[0].parse::<u32>() else {
            continue;
        };
        // Support both official 11-column query and legacy 7-column test fixtures.
        if fields.len() >= 10 {
            let name = if fields[2].is_empty() {
                format!("GPU {index}")
            } else {
                fields[2].to_string()
            };
            let driver = fields
                .get(10)
                .copied()
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            devices.push(AcceleratorDeviceInfo {
                vendor: AcceleratorVendor::Nvidia,
                index,
                uuid: fields[1].to_string(),
                name,
                utilization_percent: parse_csv_number(fields.get(3).copied()),
                memory_used_mb: parse_csv_number(fields.get(4).copied()),
                memory_total_mb: parse_csv_number(fields.get(5).copied()),
                temperature_c: parse_csv_number(fields.get(6).copied()),
                power_draw_w: parse_csv_number(fields.get(7).copied()),
                power_limit_w: parse_csv_number(fields.get(8).copied()),
                fan_percent: parse_csv_number(fields.get(9).copied()),
                driver_version: driver,
                health: None,
            });
        } else if fields.len() >= 7 {
            devices.push(AcceleratorDeviceInfo {
                vendor: AcceleratorVendor::Nvidia,
                index,
                uuid: String::new(),
                name: fields[1].to_string(),
                utilization_percent: parse_csv_number(fields.get(2).copied()),
                memory_used_mb: parse_csv_number(fields.get(3).copied()),
                memory_total_mb: parse_csv_number(fields.get(4).copied()),
                temperature_c: parse_csv_number(fields.get(5).copied()),
                power_draw_w: parse_csv_number(fields.get(6).copied()),
                power_limit_w: None,
                fan_percent: None,
                driver_version: None,
                health: None,
            });
        }
    }
    devices
}

pub fn parse_nvidia_processes(
    section_text: &str,
    devices: &[AcceleratorDeviceInfo],
) -> Vec<AcceleratorProcessInfo> {
    let mut uuid_to_index = HashMap::new();
    for d in devices {
        if !d.uuid.is_empty() {
            uuid_to_index.insert(d.uuid.as_str(), d.index);
        }
    }
    let mut processes = Vec::new();
    for line in section_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("__NC_") {
            continue;
        }
        let fields: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        if fields.len() < 3 {
            continue;
        }
        let Ok(pid) = fields[1].parse::<u32>() else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        let gpu_index = uuid_to_index.get(fields[0]).copied().unwrap_or(0);
        processes.push(AcceleratorProcessInfo {
            vendor: AcceleratorVendor::Nvidia,
            gpu_index,
            pid,
            process_name: fields[2].to_string(),
            memory_used_mb: parse_csv_number(fields.get(3).copied()),
        });
    }
    processes
}

pub(super) fn extract_kv_number(block: &str, labels: &[&str]) -> Option<f64> {
    for label in labels {
        let pat = format!(r"(?i){label}\s*[:=]\s*([0-9]+(?:\.[0-9]+)?)");
        if let Ok(re) = Regex::new(&pat) {
            if let Some(cap) = re.captures(block) {
                if let Ok(n) = cap[1].parse::<f64>() {
                    if n.is_finite() {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

pub(super) fn extract_kv_text(block: &str, labels: &[&str]) -> Option<String> {
    let re_trailing = Regex::new(r"\s{2,}.*$").unwrap();
    for label in labels {
        let pat = format!(r"(?i){label}\s*[:=]\s*(.+)");
        if let Ok(re) = Regex::new(&pat) {
            if let Some(cap) = re.captures(block) {
                let raw = cap[1].trim();
                let cleaned = re_trailing.replace(raw, "").trim().to_string();
                if !cleaned.is_empty() {
                    return Some(cleaned);
                }
            }
        }
    }
    None
}

pub fn parse_ascend_device_block(index: u32, block: &str) -> AcceleratorDeviceInfo {
    let name = extract_kv_text(
        block,
        &["Product Name", "NPU Name", "Chip Name", "Model", "Board Name"],
    )
    .unwrap_or_else(|| format!("Ascend NPU {index}"));
    let utilization_percent = extract_kv_number(
        block,
        &[
            r"Aicore Usage Rate\(%\)",
            r"AICore Usage Rate\(%\)",
            "Aicore Usage Rate",
            "AI Core Usage",
        ],
    );
    let hbm_used = extract_kv_number(
        block,
        &[
            r"HBM Used Memory\(MB\)",
            r"HBM Memory Usage\(MB\)",
            r"Used HBM Memory\(MB\)",
            "Used HBM Memory",
        ],
    );
    let hbm_total = extract_kv_number(
        block,
        &[
            r"HBM Total Memory\(MB\)",
            r"HBM Capacity\(MB\)",
            r"Total HBM Memory\(MB\)",
            "Total HBM Memory",
        ],
    );
    let hbm_usage_rate =
        extract_kv_number(block, &[r"HBM Usage Rate\(%\)", "HBM Usage Rate"]);

    let re_pair1 =
        Regex::new(r"(?i)HBM[^\n]*?(?:Memory|Usage)\([^\n]*?(\d+(?:\.\d+)?)\s*/\s*(\d+(?:\.\d+)?)")
            .unwrap();
    let re_pair2 =
        Regex::new(r"(?i)HBM Used Memory[^\n]*?(\d+(?:\.\d+)?)\s*/\s*(\d+(?:\.\d+)?)").unwrap();
    let hbm_pair = re_pair1.captures(block).or_else(|| re_pair2.captures(block));

    let mut memory_used_mb = hbm_pair
        .as_ref()
        .and_then(|c| c[1].parse::<f64>().ok())
        .or(hbm_used);
    let memory_total_mb = hbm_pair
        .as_ref()
        .and_then(|c| c[2].parse::<f64>().ok())
        .or(hbm_total);

    if memory_used_mb.is_none() {
        if let (Some(rate), Some(total)) = (hbm_usage_rate, memory_total_mb) {
            if total > 0.0 {
                memory_used_mb = Some((rate / 100.0) * total);
            }
        }
    }

    let temperature_c =
        extract_kv_number(block, &[r"Temperature\(C\)", r"Temp\(C\)", "Temperature"]);
    let power_draw_w = extract_kv_number(
        block,
        &[
            r"NPU Real-time Power\(W\)",
            r"Power Dissipation\(W\)",
            r"Power\(W\)",
            "Power",
        ],
    );
    let health = extract_kv_text(block, &["Health", "Health Status"]);

    AcceleratorDeviceInfo {
        vendor: AcceleratorVendor::Ascend,
        index,
        uuid: String::new(),
        name,
        utilization_percent,
        memory_used_mb,
        memory_total_mb,
        temperature_c,
        power_draw_w,
        power_limit_w: None,
        fan_percent: None,
        driver_version: None,
        health,
    }
}

pub fn parse_ascend_info_table(section_text: &str) -> Vec<AcceleratorDeviceInfo> {
    let lines: Vec<&str> = section_text.lines().collect();
    let driver_version = extract_ascend_driver_version(section_text);
    let summary_re =
        Regex::new(r"^\|\s*(\d+)\s+(\S+)\s+\|\s*(\S+)\s+\|\s*(\S+)\s+(\d+(?:\.\d+)?)\b").unwrap();
    let bus_chip_re =
        Regex::new(r"^\|\s*(\d+)\s*(\d*)\s*\|\s*([0-9A-Fa-f:.]+|NA)\s*\|\s*(\d+(?:\.\d+)?)\b")
            .unwrap();
    let legacy_chip_re = Regex::new(
        r"^\|\s*(\d+)\s+\d+\s+\d+\s+(\d+(?:\.\d+)?)\s+(\d+(?:\.\d+)?)\s*/\s*(\d+(?:\.\d+)?)\s+(\d+(?:\.\d+)?)\s*/\s*(\d+(?:\.\d+)?)",
    )
    .unwrap();
    let pair_re = Regex::new(r"(\d+(?:\.\d+)?)\s*/\s*(\d+(?:\.\d+)?)").unwrap();

    let mut devices: Vec<AcceleratorDeviceInfo> = Vec::new();
    let mut chip_counts: Vec<usize> = Vec::new();
    let mut last_idx: Option<usize> = None;

    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        if !line.starts_with('|') {
            i += 1;
            continue;
        }
        if let Some(summary) = summary_re.captures(line) {
            let Ok(index) = summary[1].parse::<u32>() else {
                i += 1;
                continue;
            };
            let name = summary[2].trim();
            if name.is_empty()
                || name.eq_ignore_ascii_case("NPU")
                || name.eq_ignore_ascii_case("Chip")
                || name.eq_ignore_ascii_case("Name")
            {
                i += 1;
                continue;
            }
            let (dev_pos, is_new) = if let Some(pos) = devices.iter().position(|d| d.index == index)
            {
                let dev = &mut devices[pos];
                if dev.name.is_empty() {
                    dev.name = name.to_string();
                }
                dev.temperature_c = max_opt_f64(dev.temperature_c, parse_csv_number(Some(&summary[5])));
                if dev.power_draw_w.is_none() {
                    dev.power_draw_w = parse_csv_number(Some(&summary[4]));
                }
                if dev
                    .health
                    .as_deref()
                    .is_none_or(|h| h.eq_ignore_ascii_case("ok"))
                {
                    let h = summary[3].trim();
                    if !h.is_empty() {
                        dev.health = Some(h.to_string());
                    }
                }
                if dev.driver_version.is_none() && driver_version.is_some() {
                    dev.driver_version = driver_version.clone();
                }
                (pos, false)
            } else {
                devices.push(AcceleratorDeviceInfo {
                    vendor: AcceleratorVendor::Ascend,
                    index,
                    uuid: String::new(),
                    name: name.to_string(),
                    utilization_percent: None,
                    memory_used_mb: None,
                    memory_total_mb: None,
                    temperature_c: parse_csv_number(Some(&summary[5])),
                    power_draw_w: parse_csv_number(Some(&summary[4])),
                    power_limit_w: None,
                    fan_percent: None,
                    driver_version: driver_version.clone(),
                    health: Some(summary[3].trim().to_string()),
                });
                chip_counts.push(0);
                (devices.len() - 1, true)
            };
            last_idx = Some(dev_pos);

            let next = lines.get(i + 1).copied().unwrap_or("").trim();
            if let Some(bus) = bus_chip_re.captures(next) {
                i += 2;
                let dev = &mut devices[dev_pos];
                dev.utilization_percent =
                    max_opt_f64(dev.utilization_percent, parse_csv_number(Some(&bus[4])));
                let pairs: Vec<_> = pair_re.captures_iter(next).collect();
                if let Some(hbm) = pairs.last() {
                    apply_mem_pair(dev, &hbm[1], &hbm[2], !is_new && chip_counts[dev_pos] > 0);
                }
                chip_counts[dev_pos] += 1;
                continue;
            }
            if let Some(leg) = legacy_chip_re.captures(next) {
                i += 2;
                let dev = &mut devices[dev_pos];
                dev.utilization_percent =
                    max_opt_f64(dev.utilization_percent, parse_csv_number(Some(&leg[2])));
                apply_mem_pair(dev, &leg[5], &leg[6], !is_new && chip_counts[dev_pos] > 0);
                chip_counts[dev_pos] += 1;
                continue;
            }
            i += 1;
            continue;
        }

        if let Some(leg) = legacy_chip_re.captures(line) {
            let idx = leg[1].parse::<u32>().ok();
            let target = idx
                .and_then(|id| devices.iter().position(|d| d.index == id))
                .or(last_idx);
            if let Some(pos) = target {
                let dev = &mut devices[pos];
                dev.utilization_percent =
                    max_opt_f64(dev.utilization_percent, parse_csv_number(Some(&leg[2])));
                apply_mem_pair(dev, &leg[5], &leg[6], chip_counts[pos] > 0);
                chip_counts[pos] += 1;
            }
            i += 1;
            continue;
        }

        if let (Some(bus), Some(pos)) = (bus_chip_re.captures(line), last_idx) {
            let dev = &mut devices[pos];
            dev.utilization_percent =
                max_opt_f64(dev.utilization_percent, parse_csv_number(Some(&bus[4])));
            let pairs: Vec<_> = pair_re.captures_iter(line).collect();
            if let Some(hbm) = pairs.last() {
                apply_mem_pair(dev, &hbm[1], &hbm[2], chip_counts[pos] > 0);
            }
            chip_counts[pos] += 1;
        }
        i += 1;
    }

    devices
}

pub fn parse_ascend_typed_sections(section_text: &str) -> Vec<AcceleratorDeviceInfo> {
    let mut devices = Vec::new();
    for chunk in section_text.split("__NC_NPU_DEVICE__=") {
        let trimmed = chunk.trim();
        if trimmed.is_empty() || trimmed.starts_with("__NC_") {
            continue;
        }
        let (id_part, body) = match trimmed.find('\n') {
            Some(nl) => (&trimmed[..nl], &trimmed[nl + 1..]),
            None => (trimmed, ""),
        };
        if let Ok(index) = id_part.trim().parse::<u32>() {
            devices.push(parse_ascend_device_block(index, body));
        }
    }
    devices
}

pub fn parse_ascend_processes(section_text: &str) -> Vec<AcceleratorProcessInfo> {
    let re_kv = Regex::new(
        r"(?i)(?:NPU|Device)?\s*I?D?\s*[:=]?\s*(\d+).*?\b(?:PID|Pid)\s*[:=]?\s*(\d+).*?\b(?:Name|Process)\s*[:=]?\s*(\S+).*?(?:Memory|Mem)\s*[:=]?\s*(\d+(?:\.\d+)?)",
    )
    .unwrap();
    let re_info_proc =
        Regex::new(r"^\|\s*(\d+)\s+(\d+)\s+\|\s+(\d+)\s+\|\s*([^|]+?)\s*\|\s*(\d+(?:\.\d+)?)")
            .unwrap();
    let re_pipe =
        Regex::new(r"^\|\s*(\d+)\s*\|\s*\d+\s*\|\s*(\d+)\s*\|\s*([^|]+?)\s*\|\s*(\d+(?:\.\d+)?)")
            .unwrap();
    let re_ws =
        Regex::new(r"^\|\s*(\d+)\s+(\d+)\s+(\d+)\s+(\S+)\s+(\d+(?:\.\d+)?)\s*\|?\s*$").unwrap();

    let mut processes = Vec::new();
    for line in section_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.to_ascii_lowercase().contains("no running processes") {
            continue;
        }
        if let Some(c) = re_kv.captures(trimmed) {
            if let Ok(pid) = c[2].parse::<u32>() {
                if pid > 0 {
                    processes.push(AcceleratorProcessInfo {
                        vendor: AcceleratorVendor::Ascend,
                        gpu_index: c[1].parse().unwrap_or(0),
                        pid,
                        process_name: c[3].to_string(),
                        memory_used_mb: parse_csv_number(Some(&c[4])),
                    });
                }
            }
            continue;
        }
        if let Some(c) = re_info_proc.captures(trimmed) {
            if let Ok(pid) = c[3].parse::<u32>() {
                if pid > 0 {
                    processes.push(AcceleratorProcessInfo {
                        vendor: AcceleratorVendor::Ascend,
                        gpu_index: c[1].parse().unwrap_or(0),
                        pid,
                        process_name: c[4].trim().to_string(),
                        memory_used_mb: parse_csv_number(Some(&c[5])),
                    });
                }
            }
            continue;
        }
        if let Some(c) = re_pipe.captures(trimmed) {
            if let Ok(pid) = c[2].parse::<u32>() {
                if pid > 0 {
                    processes.push(AcceleratorProcessInfo {
                        vendor: AcceleratorVendor::Ascend,
                        gpu_index: c[1].parse().unwrap_or(0),
                        pid,
                        process_name: c[3].trim().to_string(),
                        memory_used_mb: parse_csv_number(Some(&c[4])),
                    });
                }
            }
            continue;
        }
        if let Some(c) = re_ws.captures(trimmed) {
            if let Ok(pid) = c[3].parse::<u32>() {
                if pid > 0 {
                    processes.push(AcceleratorProcessInfo {
                        vendor: AcceleratorVendor::Ascend,
                        gpu_index: c[1].parse().unwrap_or(0),
                        pid,
                        process_name: c[4].to_string(),
                        memory_used_mb: parse_csv_number(Some(&c[5])),
                    });
                }
            }
        }
    }
    processes
}

pub fn dedupe_accelerator_processes(
    processes: Vec<AcceleratorProcessInfo>,
) -> Vec<AcceleratorProcessInfo> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in processes {
        let key = format!(
            "{}:{}:{}:{}",
            p.vendor.as_str(),
            p.gpu_index,
            p.pid,
            p.process_name
        );
        if seen.insert(key) {
            out.push(p);
        }
    }
    out
}

pub(super) fn slice_marked_section<'a>(text: &'a str, begin: &str, ends: &[&str]) -> &'a str {
    let Some(start) = text.find(begin) else {
        return "";
    };
    let from = start + begin.len();
    let rest = &text[from..];
    let mut end = rest.len();
    for marker in ends {
        if let Some(idx) = rest.find(marker) {
            if idx < end {
                end = idx;
            }
        }
    }
    &rest[..end]
}

pub fn parse_accelerator_snapshot(stdout: &str) -> AcceleratorSnapshot {
    let nvidia_devices_text = slice_marked_section(
        stdout,
        "__NC_NVIDIA_DEVICES__",
        &["__NC_NVIDIA_PROCESSES__", "__NC_NPU_BEGIN__", "__NC_ACCEL_END__"],
    );
    let nvidia_procs_text = slice_marked_section(
        stdout,
        "__NC_NVIDIA_PROCESSES__",
        &["__NC_NPU_BEGIN__", "__NC_ACCEL_END__"],
    );
    let npu_section =
        slice_marked_section(stdout, "__NC_NPU_BEGIN__", &["__NC_NPU_END__", "__NC_ACCEL_END__"]);

    let nvidia_devices = parse_nvidia_devices(nvidia_devices_text);
    let nvidia_processes = parse_nvidia_processes(nvidia_procs_text, &nvidia_devices);

    let mut ascend_devices = parse_ascend_typed_sections(npu_section);
    let info_dump = slice_marked_section(
        npu_section,
        "__NC_NPU_INFO__",
        &["__NC_NPU_PROCS__", "__NC_NPU_END__"],
    );
    let info_src = if !info_dump.is_empty() {
        info_dump
    } else {
        npu_section
    };
    let table_devices = parse_ascend_info_table(info_src);
    if ascend_devices.is_empty() {
        ascend_devices = table_devices;
    } else if !table_devices.is_empty() {
        for td in table_devices {
            if let Some(existing) = ascend_devices.iter_mut().find(|d| d.index == td.index) {
                if existing.name.is_empty()
                    || existing
                        .name
                        .to_ascii_lowercase()
                        .starts_with("ascend npu")
                {
                    existing.name = td.name;
                }
                if existing.utilization_percent.is_none() {
                    existing.utilization_percent = td.utilization_percent;
                }
                if existing.memory_used_mb.is_none() {
                    existing.memory_used_mb = td.memory_used_mb;
                }
                if existing.memory_total_mb.is_none() {
                    existing.memory_total_mb = td.memory_total_mb;
                }
                if existing.temperature_c.is_none() {
                    existing.temperature_c = td.temperature_c;
                }
                if existing.power_draw_w.is_none() {
                    existing.power_draw_w = td.power_draw_w;
                }
                if existing.health.is_none() {
                    existing.health = td.health;
                }
            } else {
                ascend_devices.push(td);
            }
        }
    }

    let ascend_proc_text = slice_marked_section(npu_section, "__NC_NPU_PROCS__", &["__NC_NPU_END__"]);
    let mut raw_ascend_procs = parse_ascend_processes(ascend_proc_text);
    raw_ascend_procs.extend(parse_ascend_processes(info_src));
    let ascend_processes = dedupe_accelerator_processes(raw_ascend_procs);

    if let Some(ver) = extract_ascend_driver_version(info_src) {
        for d in &mut ascend_devices {
            if d.driver_version.is_none() {
                d.driver_version = Some(ver.clone());
            }
        }
    }

    let nvidia_driver_version = nvidia_devices
        .iter()
        .find_map(|d| d.driver_version.clone());

    let mut devices = Vec::with_capacity(nvidia_devices.len() + ascend_devices.len());
    devices.extend(nvidia_devices);
    devices.extend(ascend_devices);
    devices.sort_by(|a, b| {
        a.vendor
            .as_str()
            .cmp(b.vendor.as_str())
            .then_with(|| a.index.cmp(&b.index))
    });

    let mut processes = Vec::with_capacity(nvidia_processes.len() + ascend_processes.len());
    processes.extend(nvidia_processes);
    processes.extend(ascend_processes);

    AcceleratorSnapshot {
        devices,
        processes,
        nvidia_driver_version,
        probed_at: now_epoch_ms(),
    }
}

pub fn parse_gpu_output(raw: &str) -> Vec<GpuAcceleratorInfo> {
    if raw.contains("__NC_ACCEL_BEGIN__")
        || raw.contains("__NC_NVIDIA_DEVICES__")
        || raw.contains("__NC_NPU_BEGIN__")
    {
        return parse_accelerator_snapshot(raw)
            .devices
            .into_iter()
            .map(|d| d.to_legacy())
            .collect();
    }
    parse_nvidia_devices(raw)
        .into_iter()
        .map(|d| d.to_legacy())
        .collect()
}

// ===========================================================================
// Pure Parsers: Listening Ports (`portOps.cjs`)
// ===========================================================================

