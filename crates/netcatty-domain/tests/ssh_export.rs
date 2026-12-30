use netcatty_domain::{importers::serialize_ssh_hosts, models::Host};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OriginalCase {
    hosts: Vec<Host>,
    all_hosts: Option<Vec<Host>>,
    config: String,
}

#[test]
fn original_ssh_export_examples_match_byte_for_byte() {
    for (index, line) in include_str!("fixtures/official-ssh-export-cases.jsonl")
        .lines()
        .enumerate()
    {
        let OriginalCase {
            hosts,
            all_hosts,
            config,
        } = serde_json::from_str(line).unwrap();
        let actual = serialize_ssh_hosts(&hosts, all_hosts.as_deref().unwrap_or(&hosts)).unwrap();
        assert_eq!(actual, config, "original case {}", index + 1);
    }
}

#[test]
fn managing_existing_files_preserves_the_same_blocks_as_the_original() {
    #[derive(Deserialize)]
    struct Case {
        hosts: Vec<Host>,
        existing: String,
        config: String,
    }
    for line in include_str!("fixtures/official-ssh-merge-cases.jsonl").lines() {
        let Case {
            hosts,
            existing,
            config,
        } = serde_json::from_str(line).unwrap();
        let first = netcatty_domain::importers::merge_managed_ssh_config(&existing, &hosts, &hosts)
            .unwrap();
        assert_eq!(first, config);
        let second =
            netcatty_domain::importers::merge_managed_ssh_config(&first, &hosts, &hosts).unwrap();
        assert_eq!(second, first);
    }
}
