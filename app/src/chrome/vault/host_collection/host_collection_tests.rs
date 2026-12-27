use super::*;

#[cfg(test)]
mod tests {
    use super::{TREE_CHECKBOX_GAP, TREE_CHECKBOX_WIDTH, ordered_tree_groups, tree_host_row_left_padding};
    use crate::model::{VaultSortMode, sample_host_groups, sample_ungrouped_hosts};

    #[test]
    fn child_group_counts_include_nested_hosts_and_preserve_empty_siblings() {
        let folders = ["Ops/EU/Empty".to_string(), "Ops/US/DB".to_string()];
        let hosts = ["Ops", "Ops/EU/DB", "Ops/EU/DB", "Ops/US/DB", "Ops2/EU/DB", "General"];
        let counts = |prefix: &str| super::child_group_counts(prefix, &folders, hosts.into_iter());
        let (root, has_general_child) = counts("");
        assert_eq!(root["Ops"], 4);
        assert_eq!(root["Ops2"], 1);
        assert!(!has_general_child);
        assert_eq!(counts("Ops/").0, [("EU", 2), ("US", 1)].into());
        assert_eq!(counts("Ops/EU/").0, [("DB", 2), ("Empty", 0)].into());
        assert_eq!(counts("Ops/US/").0, [("DB", 1)].into());
        assert!(counts("Ops/US/DB/").0.is_empty());
        assert!(super::child_group_counts("", &folders, ["General/Sub"].into_iter()).1);
    }

    #[test]
    fn serial_card_shows_operator_and_tree_uses_full_baud() {
        let host = netcatty_domain::models::Host {
            hostname: "/dev/ttyUSB4".into(),
            username: "operator".into(),
            protocol: Some(serde_json::from_str(r#""serial""#).unwrap()),
            serial_config: Some(serde_json::from_value(serde_json::json!({
                "path": "/dev/ttyUSB4", "baudRate": 250000,
            })).unwrap()),
            ..Default::default()
        };
        let row = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        assert_eq!(row.vault_card_subtitle(), "operator@/dev/ttyUSB4");
        assert_eq!(super::tree_subtitle(&row, Some(&host), &[]), "operator@/dev/ttyUSB4:250000");
    }

    #[test]
    fn telnet_tree_preserves_payload_indices_after_filter_and_sort() {
        use crate::runtime::vault_runtime::domain_host_to_ui;
        use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol};

        let payload = [("z", "lab Z", 2321), ("x", "hidden", 2322), ("a", "lab A", 2323)]
            .map(|(id, label, port)| Host {
                id: id.into(), label: label.into(), hostname: "node".into(),
                protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet)),
                username: "legacy".into(), telnet_username: Some(id.into()),
                telnet_port: Some(port), ..Default::default()
            });
        let rows = payload.each_ref().map(domain_host_to_ui);
        let mut visible: Vec<_> = rows.iter().enumerate()
            .filter(|(_, host)| host.matches_search("lab", None))
            .map(|(original_index, host)| super::HostWithGroup {
                host, original_index, group_name: None, order: None,
            }).collect();
        super::sort_hosts(&mut visible, VaultSortMode::Az);
        assert_eq!(visible.len(), 2);
        for (row, index, expected) in [(&visible[0], 2, "a@node:2323"), (&visible[1], 0, "z@node:2321")] {
            assert_eq!(row.original_index, index);
            let source = &payload[row.original_index];
            assert_eq!(source.id, row.host.id);
            assert_eq!(super::tree_subtitle(row.host, Some(source), &[]), expected);
            assert_eq!(row.host.vault_card_subtitle(), "legacy@node");
        }
    }

    #[test]
    fn deep_tree_checkbox_slot_tracks_each_level() {
        for (depth, checkbox) in [(4, 68.0), (5, 84.0), (15, 244.0), (16, 260.0)] {
            assert_eq!(tree_host_row_left_padding(depth, true), checkbox);
            assert_eq!(tree_host_row_left_padding(depth, false), checkbox + 24.0);
        }
    }

    #[test]
    fn telnet_tree_inherits_only_missing_fields() {
        use crate::runtime::vault_runtime::domain_host_to_ui;
        use netcatty_domain::models::{BuiltInHostProtocol, GroupConfig, Host, HostProtocol};
        let mut host = Host {
            hostname: "lab".into(), group: Some("ops".into()), username: "root".into(),
            protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Telnet)),
            port: None, ..Default::default()
        };
        let groups = [GroupConfig {
            path: "ops".into(), telnet_username: Some("team".into()), telnet_port: Some(2324),
            ..Default::default()
        }];
        let row = domain_host_to_ui(&host);
        assert_eq!(super::tree_subtitle(&row, Some(&host), &[]), "root@lab:23");
        assert_eq!(super::tree_subtitle(&row, Some(&host), &groups), "team@lab:2324");
        host.telnet_username = Some(String::new());
        assert_eq!(super::tree_subtitle(&row, Some(&host), &groups), "@lab:2324");
    }

    #[test]
    fn telnet_tree_display_preserves_editable_credentials() {
        use crate::runtime::vault_runtime::{domain_host_to_ui, merge_ui_host_into_domain};
        use netcatty_domain::models::{BuiltInHostProtocol as Protocol, Host, HostProtocol};

        for (protocol, user, port, expected) in [
            (Protocol::Telnet, Some(" cedarlab "), Some(2323), "cedarlab@lab:2323"),
            (Protocol::Telnet, None, None, "root@lab:2222"),
            (Protocol::Telnet, Some(""), Some(2323), "@lab:2323"),
            (Protocol::Telnet, Some("  "), None, "@lab:2222"),
            (Protocol::Ssh, Some("cedarlab"), Some(2323), "root@lab:2222"),
        ] {
            let host = Host {
                hostname: "lab".into(), username: "root".into(), port: Some(2222),
                protocol: Some(HostProtocol::BuiltIn(protocol)),
                telnet_username: user.map(str::to_owned), telnet_port: port,
                ..Default::default()
            };
            let mut row = domain_host_to_ui(&host);
            assert_eq!(super::tree_subtitle(&row, Some(&host), &[]), expected);
            assert_eq!(row.vault_card_subtitle(), "root@lab");
            row.label = "renamed".into();
            let saved = merge_ui_host_into_domain(&row, None, Some(host));
            assert_eq!(saved.username, "root");
            assert_eq!(saved.port, Some(2222));
            assert_eq!(saved.telnet_username.as_deref(), user);
            assert_eq!(saved.telnet_port, port);
        }
    }

    #[test]
    fn grid_columns_require_the_full_fractional_card_width() {
        for (width, columns) in [(452.0, 2), (684.0, 3), (916.0, 4)] {
            assert_eq!(super::compute_grid_columns(width - 0.25), columns - 1);
            assert_eq!(super::compute_grid_columns(width + 0.25), columns);
        }
        assert_eq!(super::compute_grid_columns(1148.0), 4);
        for width in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 0.0] {
            assert_eq!(super::compute_grid_columns(width), 1);
        }
    }

    #[test]
    fn tree_host_avatars_stay_aligned_when_toggling_selection() {
        for (depth, expected) in [(0, 28.0), (1, 44.0), (2, 60.0)] {
            assert_eq!(tree_host_row_left_padding(depth, false), expected);
            assert_eq!(tree_host_row_left_padding(depth, true) + TREE_CHECKBOX_WIDTH + TREE_CHECKBOX_GAP, expected);
        }
    }

    #[test]
    fn tree_groups_and_subtitles_match_official_format() {
        let groups = sample_host_groups();
        let ungrouped = sample_ungrouped_hosts();

        let homelab = groups
            .iter()
            .find(|g| g.name == "Homelab")
            .expect("Homelab group fixture");
        assert_eq!(homelab.hosts.len(), 2);
        assert_eq!(ungrouped.len(), 2);

        let prod_eu = &groups[0].hosts[0];
        assert_eq!(prod_eu.vault_tree_subtitle(), "ops@10.24.8.14:22");
        let db_replica = &groups[0].hosts[2];
        assert_eq!(db_replica.vault_tree_subtitle(), "postgres@10.24.12.22:22");
        let bastion = &ungrouped[0];
        assert_eq!(bastion.vault_tree_subtitle(), "admin@203.0.113.10:22");
        let win_jump = &ungrouped[1];
        assert_eq!(win_jump.vault_tree_subtitle(), "administrator@10.24.2.50");

        let tree = netcatty_domain::host_tree::HostGroupTree::from_grouped_ids(std::iter::empty(), groups.iter().map(|g|g.path.as_str()));
        let order = groups.iter().enumerate().map(|(i,g)|(g.path.clone(),i)).collect();
        let manual_names: Vec<&str> = ordered_tree_groups(&tree.root_children, VaultSortMode::Manual, &order)
            .into_iter()
            .map(|g| g.name.as_str())
            .collect();
        assert_eq!(manual_names, vec!["Production", "Staging", "Homelab"]);

        let az_names: Vec<&str> = ordered_tree_groups(&tree.root_children, VaultSortMode::Az, &order)
            .into_iter()
            .map(|g| g.name.as_str())
            .collect();
        assert_eq!(az_names, vec!["Homelab", "Production", "Staging"]);
    }
}
