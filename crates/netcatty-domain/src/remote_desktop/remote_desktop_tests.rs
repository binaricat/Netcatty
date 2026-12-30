use super::*;

#[cfg(test)]
mod tests {
    use serde_json::json;
    use crate::models::IdentityAuthMethod;

    #[test]
    fn windows_tls_is_opt_in_and_survives_rdp_normalization() {
        let default = normalize_rdp_config(None);
        assert!(serde_json::to_value(default).unwrap().get("windowsTls").is_none());
        for enabled in [false, true] {
            let cfg = serde_json::from_value(json!({"windowsTls": enabled})).unwrap();
            let saved = normalize_rdp_config(Some(&cfg));
            assert_eq!(saved.windows_tls, Some(enabled));
            assert_eq!(saved.ignore_cert_errors, Some(false));
        }
    }

    #[test]
    fn desktop_password_does_not_depend_on_ssh_auth_method() {
        for (protocol, kind) in [
            (RemoteDesktopProtocol::Rdp, BuiltInHostProtocol::Rdp),
            (RemoteDesktopProtocol::Vnc, BuiltInHostProtocol::Vnc),
        ] {
            for path in ["standalone", "companion", "shared"] {
                let mut host = Host {
                    protocol: Some(HostProtocol::BuiltIn(if path == "standalone" {
                        kind.clone()
                    } else {
                        BuiltInHostProtocol::Ssh
                    })),
                    password: Some("unrelated".into()),
                    ..Default::default()
                };
                let mut rdp = RdpConfig::default();
                let mut vnc = VncConfig::default();
                if path == "companion" {
                    rdp.identity_id = Some("desk".into());
                    vnc.identity_id = Some("desk".into());
                } else {
                    host.identity_id = Some("desk".into());
                    rdp.use_host_credentials = Some(true);
                    vnc.use_host_credentials = Some(true);
                }
                host.rdp_config = Some(rdp);
                host.vnc_config = Some(vnc);
                for method in ["password", "key", "certificate"] {
                    let mut identity: Identity = serde_json::from_value(json!({
                        "id": "desk", "label": "Desktop", "username": "alice",
                        "authMethod": method, "created": 1, "password": "desktop"
                    })).unwrap();
                    for expected in [Some("desktop"), None] {
                        let spec = resolve_remote_desktop_connection_spec(
                            &host, protocol, std::slice::from_ref(&identity),
                        );
                        assert_eq!(spec.password.as_deref(), expected, "{path} {method}");
                        assert_eq!(spec.needs_password_prompt, expected.is_none());
                        identity.password = None;
                    }
                }
            }
        }
    }

    use super::*;

    #[test]
    fn sanitize_and_normalize_rdp_and_vnc_configs_strip_secrets_and_clamp_ranges() {
        // Ported from `domain/remoteDesktop.test.ts:148-191,298-310` (`10e2-012`, `10e2-013`)
        let mut raw_rdp = RdpConfig {
            enabled: Some(true),
            port: Some(3390),
            domain: Some("  CORP  ".into()),
            width: Some(100),
            height: Some(99999),
            color_depth: Some(15), // invalid -> stripped
            ..RdpConfig::default()
        };
        raw_rdp.extras.insert("password".into(), json!("secret"));
        raw_rdp.extras.insert("sharedFolders".into(), json!(["/tmp"]));
        raw_rdp.extras.insert("localDrives".into(), json!(["C:"]));
        let clean = sanitize_rdp_config(&raw_rdp).expect("sanitized");
        assert!(clean.extras.is_empty());
        assert_eq!(clean.domain.as_deref(), Some("CORP"));
        assert_eq!(clean.width, Some(200));
        assert_eq!(clean.height, Some(8192));
        assert_eq!(clean.color_depth, None);

        let norm_rdp = normalize_rdp_config(Some(&raw_rdp));
        assert_eq!(norm_rdp.port, Some(3390));
        assert_eq!(norm_rdp.color_depth, Some(32));
        assert_eq!(norm_rdp.audio_enabled, Some(true));
        assert_eq!(norm_rdp.clipboard_sync, Some(true));

        let mut raw_vnc = VncConfig {
            port: Some(5901),
            quality: Some(99),
            compression_level: Some(42),
            ..VncConfig::default()
        };
        raw_vnc.extras.insert("password".into(), json!("vncpass"));
        raw_vnc.extras.insert("unknown".into(), json!(123));
        let clean_vnc = sanitize_vnc_config(&raw_vnc).expect("sanitized vnc");
        assert!(clean_vnc.extras.is_empty());
        assert_eq!(clean_vnc.quality, Some(9));
        assert_eq!(clean_vnc.compression_level, Some(9));

        let norm_vnc = normalize_vnc_config(None);
        assert_eq!(norm_vnc.port, Some(5900));
        assert_eq!(norm_vnc.quality, Some(6));
        assert_eq!(norm_vnc.compression_level, Some(2));
        assert_eq!(norm_vnc.shared_session, Some(true));
    }

    #[test]
    fn resolve_remote_desktop_connection_spec_handles_standalone_and_companion() {
        // Ported from `domain/remoteDesktop.test.ts:225-296` (`10e2-015`)
        let ident = Identity {
            id: "id-1".into(),
            label: "Corp Admin".into(),
            username: "CORP\\alice".into(),
            domain: None,
            auth_method: IdentityAuthMethod::Password,
            password: Some("id-secret".into()),
            key_id: None,
            created: 0,
            order: None,
            extras: BTreeMap::new(),
        };

        // Companion RDP on SSH host defaults to tunneling via 127.0.0.1 and never leaks host password unless opted in
        let ssh_host = Host {
            id: "h-ssh".into(),
            label: "Bastion".into(),
            hostname: "bastion.example.com".into(),
            port: Some(22),
            username: "root".into(),
            password: Some("ssh-pass".into()),
            protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
            rdp_config: Some(RdpConfig {
                enabled: Some(true),
                port: Some(3389),
                ..RdpConfig::default()
            }),
            ..Host::default()
        };
        let companion = resolve_remote_desktop_connection_spec(
            &ssh_host,
            RemoteDesktopProtocol::Rdp,
            &[ident.clone()],
        );
        assert!(companion.is_companion);
        assert!(companion.tunnel_via_host_ssh);
        assert_eq!(companion.hostname, "127.0.0.1");
        assert_eq!(companion.host_hostname, "bastion.example.com");
        assert_eq!(companion.password, None);
        assert!(companion.needs_password_prompt);
        assert_eq!(companion.credential_source, RemoteDesktopCredentialSource::Prompt);

        // Standalone RDP with identity splits DOMAIN\user and resolves password
        let rdp_host = Host {
            id: "h-rdp".into(),
            label: "WinBox".into(),
            hostname: "win.internal".into(),
            port: Some(3399),
            identity_id: Some("id-1".into()),
            protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
            ..Host::default()
        };
        let standalone = resolve_remote_desktop_connection_spec(
            &rdp_host,
            RemoteDesktopProtocol::Rdp,
            &[ident],
        );
        assert!(!standalone.is_companion);
        assert!(!standalone.tunnel_via_host_ssh);
        assert_eq!(standalone.hostname, "win.internal");
        assert_eq!(standalone.port, 3399);
        assert_eq!(standalone.username, "alice");
        assert_eq!(standalone.domain, "CORP");
        assert_eq!(standalone.password.as_deref(), Some("id-secret"));
        assert!(!standalone.needs_password_prompt);
        assert_eq!(standalone.credential_source, RemoteDesktopCredentialSource::Identity);
    }

    #[test]
    fn rdp_file_preserves_valid_directives_when_duplicates_contain_line_separators() {
        for sep in ['\u{2028}', '\u{2029}'] {
            let parsed = parse_rdp_file(&format!(
                "full address:s:desk:3390\r\nfull address:s:bad{sep}name\r\n\
                 gatewayhostname:s:gw{sep}name\r\nusername:s:alice\r\nusername:s:no{sep}name"
            ));
            assert_eq!(parsed.hostname, "desk");
            assert_eq!(parsed.port, 3390);
            assert_eq!(parsed.username, "alice");
            assert!(parsed.gateway_hostname.is_none());
        }
    }

    #[test]
    fn rdp_file_uses_js_whitespace_for_pasted_directives_and_values() {
        let parsed = parse_rdp_file(
            "full address:s:desk\r\n\u{feff}server port:i:\u{feff}3391\r\n\
             username:s:\u{feff}CORP\\alice\r\nauthentication level:i:\u{85}0\r\n\
             \u{feff}gatewayhostname:s:\u{feff}gw",
        );
        assert_eq!(parsed.gateway_hostname.as_deref(), Some("gw"));
        let host = rdp_file_to_host_draft(&parsed, None);
        assert_eq!(host.port, Some(3391));
        assert_eq!(host.username, "alice");
        let config = host.rdp_config.unwrap();
        assert_eq!(config.domain.as_deref(), Some("CORP"));
        assert_eq!(config.ignore_cert_errors, None);
    }

    #[test]
    fn rdp_file_decode_parse_and_generate_match_official_tests() {
        // Ported from `domain/rdpFileParser.test.ts:21-175` (`10e2-039`, `10e2-040`, `10e2-041`, `10e2-042`)
        let raw_ascii = "full address:s:[2001:db8::1]:3390\r\nserver port:i:0x0d3e\r\nusername:s:alice|token-uuid\r\ndomain:s:CORP\r\ndesktopwidth:i:1920\r\ndesktopheight:i:1080\r\nsession bpp:i:15\r\ndynamic resolution:i:1\r\nredirectclipboard:i:1\r\naudiomode:i:0\r\nenablecredsspsupport:i:0\r\nauthentication level:i:0\r\nloadbalanceinfo:s:tsv://MS Terminal Services Plugin.1.Corp\r\nsignscope:s:Full Address\r\nsignature:s:ABCDEF\r\n";

        // UTF-16LE with BOM
        let mut utf16le_bom = vec![0xffu8, 0xfe];
        for u in raw_ascii.encode_utf16() {
            utf16le_bom.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_rdp_file_bytes(&utf16le_bom), raw_ascii);

        // UTF-16BE with BOM
        let mut utf16be_bom = vec![0xfeu8, 0xff];
        for u in raw_ascii.encode_utf16() {
            utf16be_bom.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(decode_rdp_file_bytes(&utf16be_bom), raw_ascii);

        // BOM-less UTF-16LE heuristic
        let mut utf16le_nobom = Vec::new();
        for u in raw_ascii.encode_utf16() {
            utf16le_nobom.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_rdp_file_bytes(&utf16le_nobom), raw_ascii);

        let parsed = parse_rdp_file_bytes(&utf16le_bom);
        assert_eq!(parsed.hostname, "2001:db8::1");
        assert_eq!(parsed.port, 3390);
        assert_eq!(parsed.username, "alice|token-uuid");
        assert_eq!(parsed.domain.as_deref(), Some("CORP"));
        assert_eq!(parsed.color_depth, Some(16));
        assert_eq!(parsed.resolution_mode, Some(RdpResolutionMode::Dynamic));
        assert_eq!(parsed.clipboard_sync, Some(true));
        assert_eq!(parsed.audio_enabled, Some(true));
        assert_eq!(parsed.security_mode, Some(RdpSecurityMode::Tls));
        assert_eq!(parsed.ignore_cert_errors, Some(true));
        assert!(parsed.has_signature);
        assert!(!parsed.raw_properties.contains_key("signature"));

        // Hex server port when full address omits port
        let hex_parsed = parse_rdp_file("full address:s:win.local\r\nserver port:i:0x0d3e\r\n");
        assert_eq!(hex_parsed.port, 3390);

        // rdp_file_to_host_draft strips .rdp extension
        let draft = rdp_file_to_host_draft(&parsed, Some("Prod-Win.RDP"));
        assert_eq!(draft.label, "Prod-Win");
        assert_eq!(draft.os, "windows");

        // generate_rdp_file_content emits CRLF, bracketed IPv6, DOMAIN\user, never passwords
        let emitted = generate_rdp_file_content(&GenerateRdpFileSpec {
            hostname: "2001:db8::1".into(),
            port: Some(3390),
            username: Some("alice".into()),
            domain: Some("CORP".into()),
            width: Some(1920),
            height: Some(1080),
            color_depth: Some(32),
            resolution_mode: Some(RdpResolutionMode::Dynamic),
            clipboard_sync: Some(true),
            audio_enabled: Some(false),
            security_mode: Some(RdpSecurityMode::Tls),
            ignore_cert_errors: Some(true),
            ..Default::default()
        });
        assert!(emitted.contains("full address:s:[2001:db8::1]:3390\r\n"));
        assert!(emitted.contains("server port:i:3390\r\n"));
        assert!(emitted.contains("prompt for credentials:i:1\r\n"));
        assert!(emitted.contains("use redirection server name:i:1\r\n"));
        assert!(emitted.contains("username:s:CORP\\alice\r\n"));
        assert!(emitted.contains("domain:s:CORP\r\n"));
        assert!(emitted.contains("audiomode:i:2\r\n"));
        assert!(emitted.contains("enablecredsspsupport:i:0\r\n"));
        assert!(emitted.contains("authentication level:i:0\r\n"));
        assert!(!emitted.contains("remoteapplication"));
        assert!(!emitted.contains("disableremoteappcapscheck"));
    }

    #[test]
    fn rdp_file_round_trips_remote_app_properties_and_omits_them_for_normal_rdp() {
        let raw = concat!(
            "full address:s:jms.example.com:33890\r\n",
            "username:s:alice|token-id\r\n",
            "remoteapplicationmode:i:1\r\n",
            "remoteapplicationprogram:s:||chrome\r\n",
            "remoteapplicationcmdline:s:--app=https://intranet.example --profile=work\r\n",
            "remoteapplicationname:s:Chrome Browser\r\n",
            "remoteapplicationfile:s:C:\\Program Files\\Chrome\\chrome.exe\r\n",
            "remoteapplicationicon:s:C:\\Program Files\\Chrome\\chrome.ico\r\n",
            "remoteapplicationexpandcmdline:i:1\r\n",
            "remoteapplicationexpandworkingdir:i:0\r\n",
            "disableremoteappcapscheck:i:1\r\n",
        );

        let parsed = parse_rdp_file(raw);
        assert_eq!(parsed.remote_application_mode, Some(true));
        assert_eq!(parsed.remote_application_program.as_deref(), Some("||chrome"));
        assert_eq!(
            parsed.remote_application_cmdline.as_deref(),
            Some("--app=https://intranet.example --profile=work")
        );
        assert_eq!(parsed.remote_application_name.as_deref(), Some("Chrome Browser"));
        assert_eq!(
            parsed.remote_application_file.as_deref(),
            Some(r"C:\Program Files\Chrome\chrome.exe")
        );
        assert_eq!(
            parsed.remote_application_icon.as_deref(),
            Some(r"C:\Program Files\Chrome\chrome.ico")
        );
        assert_eq!(parsed.remote_application_expand_cmdline, Some(true));
        assert_eq!(parsed.remote_application_expand_working_dir, Some(false));
        assert_eq!(parsed.disable_remote_app_caps_check, Some(true));

        let cfg = parsed_rdp_file_to_rdp_config(&parsed);
        assert_eq!(cfg.remote_application_mode, Some(true));
        assert_eq!(cfg.remote_application_program.as_deref(), Some("||chrome"));
        assert_eq!(
            cfg.remote_application_cmdline.as_deref(),
            Some("--app=https://intranet.example --profile=work")
        );
        assert_eq!(cfg.remote_application_name.as_deref(), Some("Chrome Browser"));
        assert_eq!(
            cfg.remote_application_file.as_deref(),
            Some(r"C:\Program Files\Chrome\chrome.exe")
        );
        assert_eq!(
            cfg.remote_application_icon.as_deref(),
            Some(r"C:\Program Files\Chrome\chrome.ico")
        );
        assert_eq!(cfg.remote_application_expand_cmdline, Some(true));
        assert_eq!(cfg.remote_application_expand_working_dir, Some(false));
        assert_eq!(cfg.disable_remote_app_caps_check, Some(true));

        let normalized = normalize_rdp_config(Some(&cfg));
        assert_eq!(normalized.remote_application_cmdline, cfg.remote_application_cmdline);
        assert_eq!(normalized.remote_application_name, cfg.remote_application_name);
        assert_eq!(normalized.remote_application_file, cfg.remote_application_file);
        assert_eq!(normalized.remote_application_icon, cfg.remote_application_icon);
        assert_eq!(normalized.remote_application_expand_cmdline, Some(true));
        assert_eq!(normalized.remote_application_expand_working_dir, Some(false));
        assert_eq!(normalized.disable_remote_app_caps_check, Some(true));

        let json_val = serde_json::to_value(&cfg).unwrap();
        assert_eq!(
            json_val["remoteApplicationCmdline"],
            "--app=https://intranet.example --profile=work"
        );
        assert_eq!(json_val["remoteApplicationName"], "Chrome Browser");
        assert_eq!(
            json_val["remoteApplicationFile"],
            r"C:\Program Files\Chrome\chrome.exe"
        );
        assert_eq!(
            json_val["remoteApplicationIcon"],
            r"C:\Program Files\Chrome\chrome.ico"
        );
        assert_eq!(json_val["remoteApplicationExpandCmdline"], true);
        assert_eq!(json_val["remoteApplicationExpandWorkingDir"], false);
        assert_eq!(json_val["disableRemoteAppCapsCheck"], true);

        let emitted = generate_rdp_file_content(&GenerateRdpFileSpec {
            hostname: parsed.hostname.clone(),
            port: Some(parsed.port),
            username: Some(parsed.username.clone()),
            remote_application_mode: normalized.remote_application_mode,
            remote_application_program: normalized.remote_application_program,
            remote_application_cmdline: normalized.remote_application_cmdline,
            remote_application_name: normalized.remote_application_name,
            remote_application_file: normalized.remote_application_file,
            remote_application_icon: normalized.remote_application_icon,
            remote_application_expand_cmdline: normalized.remote_application_expand_cmdline,
            remote_application_expand_working_dir: normalized.remote_application_expand_working_dir,
            disable_remote_app_caps_check: normalized.disable_remote_app_caps_check,
            ..Default::default()
        });
        for expected in [
            "remoteapplicationmode:i:1\r\n",
            "remoteapplicationprogram:s:||chrome\r\n",
            "remoteapplicationcmdline:s:--app=https://intranet.example --profile=work\r\n",
            "remoteapplicationname:s:Chrome Browser\r\n",
            "remoteapplicationfile:s:C:\\Program Files\\Chrome\\chrome.exe\r\n",
            "remoteapplicationicon:s:C:\\Program Files\\Chrome\\chrome.ico\r\n",
            "remoteapplicationexpandcmdline:i:1\r\n",
            "remoteapplicationexpandworkingdir:i:0\r\n",
            "disableremoteappcapscheck:i:1\r\n",
        ] {
            assert!(emitted.contains(expected), "missing {expected} in:\n{emitted}");
        }

        let normal = generate_rdp_file_content(&GenerateRdpFileSpec {
            hostname: "win.example.com".into(),
            port: Some(3389),
            username: Some("alice".into()),
            ..Default::default()
        });
        assert!(!normal.contains("remoteapplication"));
        assert!(!normal.contains("disableremoteappcapscheck"));
    }

    #[test]
    fn action_codec_high_risk_chords_and_secret_detector_match_official_tests() {
        // Ported from `domain/remoteDesktopActionCodec.test.ts:24-208` (`10e2-023`..`031`)
        assert_eq!(
            format_parsed_key_chord(&parse_key_chord("ctrl+shift+esc").unwrap()),
            "Ctrl+Shift+Escape"
        );
        assert_eq!(
            format_parsed_key_chord(&parse_key_chord("Ctrl++").unwrap()),
            "Ctrl++"
        );
        assert_eq!(parse_key_chord("Ctrl+Ctrl"), None);
        assert_eq!(resolve_chord_to_rdp_scancodes("Ctrl+Alt+Del"), Some(vec![0x001d, 0x0038, 0xe053]));
        assert_eq!(resolve_key_to_vnc_keysym("A"), Some(0x0041));
        assert_eq!(resolve_key_to_vnc_keysym("中"), Some(0x0100_4e2d));
        assert_eq!(permille_to_framebuffer_coord(500.0, 1920.0), 960);

        for dangerous in [
            "Ctrl+Alt+Del",
            "Ctrl+Alt+End",
            "Ctrl+Alt+Backspace",
            "Ctrl+Alt+F2",
            "Alt+F4",
            "Ctrl+Shift+Esc",
            "Win+R",
            "Win+L",
            "Win+X",
            "Cmd+Q",
            "Alt+PrintScreen",
        ] {
            let act = RemoteDesktopAction::Key {
                key: dangerous.into(),
            };
            assert!(
                is_high_risk_remote_desktop_action(&act),
                "expected high risk: {dangerous}"
            );
        }
        assert!(!is_high_risk_remote_desktop_action(&RemoteDesktopAction::Key {
            key: "Ctrl+C".into()
        }));

        // Pre-validation fallback finds high-risk chord even alongside malformed sibling (`10e2-029`)
        let raw_input = json!({
            "actions": [
                {"type": "click", "x": 99999, "y": 10},
                {"type": "key", "key": "win+r"}
            ]
        });
        let hits = find_high_risk_remote_desktop_actions_from_input(&raw_input);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].index, 1);
        assert_eq!(hits[0].chord, "Meta+R");

        // Secret detector (`10e2-030`)
        assert!(looks_like_remote_desktop_secret("sk-proj-1234567890abcdef"));
        assert!(looks_like_remote_desktop_secret("ghp_1234567890abcdef"));
        assert!(looks_like_remote_desktop_secret("AKIAIOSFODNN7EXAMPLE"));
        assert!(looks_like_remote_desktop_secret("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.sig"));
        assert!(looks_like_remote_desktop_secret("-----BEGIN RSA PRIVATE KEY-----"));
        assert!(looks_like_remote_desktop_secret("password=supersecret"));
        assert!(looks_like_remote_desktop_secret("Ab3$Ef7!Gh9@Ij1#"));
        assert!(!looks_like_remote_desktop_secret("https://example.com/Path123/Index"));
        assert!(!looks_like_remote_desktop_secret("/usr/local/bin/MyTool-v2.3"));
        assert!(!looks_like_remote_desktop_secret("C:\\Users\\Alice\\Work123"));
        assert!(!looks_like_remote_desktop_secret("--enable-Feature123"));

        let actions = validate_and_normalize_remote_desktop_actions(&json!([
            {"type": "type", "text": "sk-secret-token-12345"},
            {"type": "key", "key": "enter"}
        ]))
        .unwrap();
        assert_eq!(
            summarize_remote_desktop_actions(&actions, true),
            "Type \"[REDACTED]\" -> Press Enter"
        );
        let audited = sanitize_remote_desktop_actions_for_audit(&actions);
        assert_eq!(
            audited[0],
            RemoteDesktopAction::Type {
                text: "[REDACTED]".into()
            }
        );
    }

    #[test]
    fn companion_protocols_and_fixed_resolution_follow_the_saved_host() {
        assert!(is_vnc_protocol(Some("VnC")));
        assert!(is_rdp_protocol(Some("RDP")));
        assert!(is_remote_desktop_protocol(Some("vnc")));
        assert!(!is_remote_desktop_protocol(Some("ssh")));
        assert!(!is_remote_desktop_protocol(None));

        let mut ssh = Host {
            id: "ssh".into(),
            hostname: "edge.example".into(),
            port: Some(22),
            protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Ssh)),
            telnet_enabled: Some(true),
            rdp_config: Some(RdpConfig { enabled: Some(true), default_connect: Some(true), port: Some(3389), ..RdpConfig::default() }),
            vnc_config: Some(VncConfig { enabled: Some(true), ..VncConfig::default() }),
            ..Host::default()
        };
        assert_eq!(get_available_remote_desktop_protocols(&ssh), ["rdp", "vnc"]);
        assert_eq!(get_host_enabled_protocols(&ssh), ["ssh", "rdp", "vnc", "telnet"]);
        assert_eq!(resolve_host_default_connect_protocol(&ssh), "rdp");
        assert_eq!(ssh.port, Some(22));

        ssh.rdp_config.as_mut().unwrap().default_connect = Some(false);
        ssh.vnc_config.as_mut().unwrap().default_connect = Some(true);
        assert_eq!(resolve_host_default_connect_protocol(&ssh), "vnc");

        let local = Host {
            protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)),
            rdp_config: Some(RdpConfig { enabled: Some(true), ..RdpConfig::default() }),
            ..Host::default()
        };
        assert!(get_host_enabled_protocols(&local).is_empty());
        assert!(get_available_remote_desktop_protocols(&local).is_empty());
        let plugin = Host {
            protocol: Some(HostProtocol::Plugin("plugin:demo".into())),
            vnc_config: Some(VncConfig { enabled: Some(true), ..VncConfig::default() }),
            ..Host::default()
        };
        assert!(!has_companion_vnc(&plugin));

        let fixed = RdpConfig {
            resolution_mode: Some(RdpResolutionMode::Fixed),
            width: Some(1280),
            height: Some(720),
            ..RdpConfig::default()
        };
        assert!(has_valid_rdp_fixed_resolution_draft(&fixed, "", ""));
        assert!(!has_valid_rdp_fixed_resolution_draft(&fixed, "10", "720"));
        assert!(has_valid_rdp_fixed_resolution(Some(RdpResolutionMode::Dynamic), None, None));
        assert!(!has_valid_rdp_fixed_resolution(Some(RdpResolutionMode::Fixed), Some(199), Some(800)));

        let mut saved = Host {
            rdp_config: Some(RdpConfig { enabled: Some(true), width: Some(50), height: Some(99_999), ..RdpConfig::default() }),
            ..Host::default()
        };
        saved.rdp_config.as_mut().unwrap().extras.insert("password".into(), json!("secret"));
        let cleaned = crate::models::sanitize_host(saved);
        let rdp = cleaned.rdp_config.unwrap();
        assert_eq!(rdp.width, Some(200));
        assert_eq!(rdp.height, Some(8192));
        assert!(rdp.extras.is_empty());
    }
}
