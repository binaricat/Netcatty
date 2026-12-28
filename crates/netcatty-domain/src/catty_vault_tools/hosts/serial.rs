use super::*;
use crate::models::{RdpConfig, SerialConfig, VncConfig};
use crate::remote_desktop::{sanitize_rdp_config, sanitize_vnc_config};

fn number(raw: &Value) -> Option<f64> {
    raw.as_f64()
        .or_else(|| raw.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
}

fn serial(raw: &Value, previous: Option<&SerialConfig>) -> Result<SerialConfig, String> {
    let parsed;
    let value = if let Some(text) = raw.as_str() {
        parsed =
            serde_json::from_str::<Value>(text).map_err(|_| "serialConfig must be valid JSON.")?;
        &parsed
    } else {
        raw
    };
    if !value.is_object() {
        return Err("serialConfig must be a JSON object.".into());
    }
    let path = value["path"].as_str().unwrap_or_default().trim();
    let baud_rate = number(&value["baudRate"])
        .filter(|n| n.fract() == 0. && *n > 0. && *n <= u32::MAX as f64)
        .filter(|_| !path.is_empty())
        .ok_or("serialConfig requires path and a positive baudRate.")? as u32;
    safe(path, "serialConfig.path")?;
    let data_bits = value
        .get("dataBits")
        .map(|v| {
            number(v)
                .filter(|n| [5., 6., 7., 8.].contains(n))
                .map(|n| n as u8)
                .ok_or("serialConfig.dataBits must be 5, 6, 7, or 8.")
        })
        .transpose()?;
    let stop_bits = value
        .get("stopBits")
        .map(|v| {
            number(v)
                .filter(|n| [1., 1.5, 2.].contains(n))
                .map(|n| n as f32)
                .ok_or("serialConfig.stopBits must be 1, 1.5, or 2.")
        })
        .transpose()?;
    let parity = value
        .get("parity")
        .map(|v| serde_json::from_value(v.clone()).map_err(|_| "serialConfig.parity is invalid."))
        .transpose()?;
    let flow_control = value
        .get("flowControl")
        .map(|v| {
            serde_json::from_value(v.clone()).map_err(|_| "serialConfig.flowControl is invalid.")
        })
        .transpose()?;
    let boolean = |key: &str| {
        value
            .get(key)
            .map(|v| flag(v).ok_or_else(|| format!("serialConfig.{key} must be true or false.")))
            .transpose()
    };
    let local_echo = boolean("localEcho")?;
    let line_mode = boolean("lineMode")?;
    // The two backspace preferences alone survive a replacement configuration.
    let backspace_behavior = match value.get("backspaceBehavior") {
        Some(raw) => Some(
            raw.as_str()
                .ok_or("serialConfig.backspaceBehavior must be default or ctrl-h.")?
                .to_owned(),
        ),
        None => previous.and_then(|config| config.backspace_behavior.clone()),
    };
    if !matches!(
        backspace_behavior.as_deref(),
        None | Some("default" | "ctrl-h")
    ) {
        return Err("serialConfig.backspaceBehavior must be default or ctrl-h.".into());
    }
    let byte_oriented_backspace = boolean("byteOrientedBackspace")?
        .or_else(|| previous.and_then(|config| config.byte_oriented_backspace));
    Ok(SerialConfig {
        path: path.into(),
        baud_rate,
        data_bits,
        stop_bits,
        parity,
        flow_control,
        local_echo,
        line_mode,
        backspace_behavior,
        byte_oriented_backspace,
        extras: Default::default(),
    })
}

// Decode each property independently: one invalid enum must not discard a valid
// sibling, and unknown keys (including credentials) never enter the host.
fn option<T: serde::de::DeserializeOwned>(raw: &Value) -> Option<T> {
    serde_json::from_value(raw.clone()).ok()
}

fn desktop_port(raw: &Value) -> Option<u16> {
    raw.as_f64()
        .filter(|n| n.fract() == 0. && (1.0..=65535.).contains(n))
        .map(|n| n as u16)
}

pub(super) fn desktop(h: &mut Host, args: &Value) {
    if let Some(v) = args.get("rdpConfig") {
        h.rdp_config = sanitize_rdp_config(&RdpConfig {
            enabled: v["enabled"].as_bool(),
            default_connect: v["defaultConnect"].as_bool(),
            port: desktop_port(&v["port"]),
            domain: option(&v["domain"]),
            identity_id: option(&v["identityId"]),
            username: option(&v["username"]),
            use_host_credentials: v["useHostCredentials"].as_bool(),
            tunnel_via_host_ssh: v["tunnelViaHostSsh"].as_bool(),
            tunnel_target_host: option(&v["tunnelTargetHost"]),
            resolution_mode: option(&v["resolutionMode"]),
            multi_monitor_mode: option(&v["multiMonitorMode"]),
            width: v["width"].as_f64().map(|n| n.round() as u32),
            height: v["height"].as_f64().map(|n| n.round() as u32),
            color_depth: v["colorDepth"]
                .as_f64()
                .filter(|n| n.fract() == 0.)
                .map(|n| n as u8),
            audio_enabled: v["audioEnabled"].as_bool(),
            clipboard_sync: v["clipboardSync"].as_bool(),
            clipboard_files_enabled: v["clipboardFilesEnabled"].as_bool(),
            security_mode: option(&v["securityMode"]),
            ignore_cert_errors: v["ignoreCertErrors"].as_bool(),
            load_balance_info: option(&v["loadBalanceInfo"]),
            alternate_shell: option(&v["alternateShell"]),
            shell_working_dir: option(&v["shellWorkingDir"]),
            remote_application_mode: v["remoteApplicationMode"].as_bool(),
            remote_application_program: option(&v["remoteApplicationProgram"]),
            remote_application_cmdline: option(&v["remoteApplicationCmdline"]),
            remote_application_name: option(&v["remoteApplicationName"]),
            remote_application_file: option(&v["remoteApplicationFile"]),
            remote_application_icon: option(&v["remoteApplicationIcon"]),
            remote_application_expand_cmdline: v["remoteApplicationExpandCmdline"].as_bool(),
            remote_application_expand_working_dir: v["remoteApplicationExpandWorkingDir"].as_bool(),
            disable_remote_app_caps_check: v["disableRemoteAppCapsCheck"].as_bool(),
            ..Default::default()
        });
    }
    if let Some(v) = args.get("vncConfig") {
        h.vnc_config = sanitize_vnc_config(&VncConfig {
            enabled: v["enabled"].as_bool(),
            default_connect: v["defaultConnect"].as_bool(),
            port: desktop_port(&v["port"]),
            identity_id: option(&v["identityId"]),
            username: option(&v["username"]),
            use_host_credentials: v["useHostCredentials"].as_bool(),
            tunnel_via_host_ssh: v["tunnelViaHostSsh"].as_bool(),
            tunnel_target_host: option(&v["tunnelTargetHost"]),
            scaling_mode: option(&v["scalingMode"]),
            quality: v["quality"].as_f64().map(|n| n.round() as u8),
            compression_level: v["compressionLevel"].as_f64().map(|n| n.round() as u8),
            view_only: v["viewOnly"].as_bool(),
            shared_session: v["sharedSession"].as_bool(),
            clipboard_sync: v["clipboardSync"].as_bool(),
            show_remote_cursor: v["showRemoteCursor"].as_bool(),
            ..Default::default()
        });
    }
}

pub(super) fn apply(
    h: &mut Host,
    old: &Host,
    args: &Value,
    hostname_provided: bool,
) -> Result<(), String> {
    let supplied = args.get("serialConfig");
    if let Some(value) = supplied {
        h.serial_config = Some(serial(value, old.serial_config.as_ref())?);
    }
    desktop(h, args);
    if h.protocol.as_ref().map(HostProtocol::as_str) != Some("serial") {
        return Ok(());
    }
    if let Some(config) = &mut h.serial_config {
        if hostname_provided && supplied.is_some() && h.hostname != config.path {
            return Err("hostname and serialConfig.path must match for serial hosts.".into());
        }
        if hostname_provided && supplied.is_none() {
            config.path.clone_from(&h.hostname);
        } else {
            h.hostname.clone_from(&config.path);
        }
        // Host.port is a network port. Never truncate rates such as 115200.
        h.port = u16::try_from(config.baud_rate).ok();
    } else if args.get("protocol").is_some()
        && old.protocol.as_ref().map(HostProtocol::as_str) != Some("serial")
    {
        return Err("serialConfig is required when protocol is serial.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::BuiltInHostProtocol;
    use serde_json::json;

    #[test]
    fn host_serial_patch_preserves_backspace_preferences_and_large_rates() {
        let old = Host::default();
        let mut h = Host {
            protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Serial)),
            ..old.clone()
        };
        assert!(apply(&mut h, &old, &json!({"protocol":"serial"}), false).is_err());
        let config = json!({
            "path":" /dev/tty USB ", "baudRate":"9600", "dataBits":7, "stopBits":"1.5",
            "flowControl":"xon/xoff","parity":"mark","lineMode":true,"localEcho":"no",
            "backspaceBehavior":"ctrl-h","byteOrientedBackspace":true,"private":"discard"
        });
        apply(
            &mut h,
            &old,
            &json!({"protocol":"serial","serialConfig":config.to_string()}),
            false,
        )
        .unwrap();
        assert_eq!(h.hostname, "/dev/tty USB");
        assert_eq!(h.port, Some(9600));
        let sc = h.serial_config.as_ref().unwrap();
        assert_eq!(sc.stop_bits, Some(1.5));
        assert_eq!(sc.local_echo, Some(false));
        assert!(sc.extras.is_empty());
        let old = h.clone();
        apply(
            &mut h,
            &old,
            &json!({"serialConfig":{"path":"COM3","baudRate":115200}}),
            false,
        )
        .unwrap();
        assert_eq!(h.hostname, "COM3");
        assert_eq!(h.port, None);
        let sc = h.serial_config.as_ref().unwrap();
        assert_eq!(sc.baud_rate, 115200);
        assert_eq!(sc.backspace_behavior.as_deref(), Some("ctrl-h"));
        assert_eq!(sc.byte_oriented_backspace, Some(true));
        assert!(sc.stop_bits.is_none() && sc.local_echo.is_none());
        let old = h.clone();
        h.hostname = "COM7".into();
        apply(&mut h, &old, &json!({"hostname":"COM7"}), true).unwrap();
        assert_eq!(h.serial_config.as_ref().unwrap().path, "COM7");
        assert!(apply(&mut h, &old, &json!({"serialConfig":config}), true).is_err());
    }

    #[test]
    fn host_serial_patch_rejects_malformed_options() {
        for raw in [
            json!(null),
            json!("{"),
            json!([]),
            json!({"path":"a\nb","baudRate":1}),
        ] {
            assert!(serial(&raw, None).is_err());
        }
        for (name, value) in [
            ("baudRate", json!(1.5)),
            ("dataBits", json!(4)),
            ("stopBits", json!(3)),
            ("parity", json!("off")),
            ("flowControl", json!("software")),
            ("localEcho", json!("maybe")),
            ("lineMode", json!(null)),
            ("backspaceBehavior", json!("BS")),
            ("byteOrientedBackspace", json!(1)),
        ] {
            let mut raw = json!({"path":"COM1","baudRate":9600});
            raw[name] = value;
            assert!(serial(&raw, None).unwrap_err().contains(name));
        }
    }

    #[test]
    fn host_serial_desktop_allowlists_valid_siblings_and_clears_only_explicit_fields() {
        let mut h = Host::default();
        desktop(
            &mut h,
            &json!({
                "rdpConfig":{"port":65536,"domain":" lab ","width":-1,"height":620.7,"securityMode":"bogus",
                    "sharedFolders":["private"],"password":"discard","clipboardSync":false},
                "vncConfig":{"username":" viewer ","quality":23,"compressionLevel":-1,"unknown":true,"password":"discard"}
            }),
        );
        assert_eq!(
            serde_json::to_value(&h.rdp_config).unwrap(),
            json!({"domain":"lab","width":200,"height":621,"clipboardSync":false})
        );
        assert_eq!(
            serde_json::to_value(&h.vnc_config).unwrap(),
            json!({"username":"viewer","quality":9,"compressionLevel":0})
        );
        desktop(&mut h, &json!({"rdpConfig":null}));
        assert!(h.rdp_config.is_none() && h.vnc_config.is_some());
    }
}
