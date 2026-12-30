//! Choices used by AppHostEditorLayer on a work tab.
use netcatty_vault_core::collect_ancestors;
use crate::{
    collation::compare,
    models::{GroupConfig, Host},
};
use std::collections::HashSet;

#[derive(Default)]
pub struct WorkEditorChoices {
    pub groups: Vec<String>,
    pub tags: Vec<String>,
}

fn sorted_unique(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut options: Vec<_> = values.filter(|v| seen.insert(v.clone())).collect();
    // JS Set preserves insertion order when localeCompare considers two spellings equal.
    options.sort_by(|a, b| compare(a, b));
    options
}

pub fn work_editor_choices(
    hosts: &[Host],
    custom_groups: &[String],
    group_configs: &[GroupConfig],
) -> WorkEditorChoices {
    let paths = custom_groups
        .iter()
        .map(String::as_str)
        .chain(group_configs.iter().map(|config| config.path.as_str()))
        .chain(hosts.iter().filter_map(|host| host.group.as_deref()));
    WorkEditorChoices {
        // The editor skips empty segments while preserving spaces in saved group names.
        groups: sorted_unique(paths.flat_map(|path| collect_ancestors(path.split('/')))),
        tags: sorted_unique(hosts.iter().flat_map(|host| host.tags.iter().cloned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_editor_choices_collect_all_sources_and_preserve_original_spellings() {
        let hosts = [
            Host {
                group: Some("/prod//web/linux/".into()),
                tags: vec!["Zulu".into(), "café".into(), "cafe\u{301}".into()],
                ..Default::default()
            },
            Host {
                group: Some("prod/web".into()),
                tags: vec!["alpha".into(), "Zulu".into(), "café".into()],
                ..Default::default()
            },
        ];
        let config = GroupConfig {
            path: "prod/db/test".into(),
            ..Default::default()
        };
        let custom = [
            "team".into(),
            "///".into(),
            " team /web".into(),
            "prod".into(),
        ];
        let choices = work_editor_choices(&hosts, &custom, &[config]);
        assert_eq!(
            choices.groups,
            [
                " team ",
                " team /web",
                "prod",
                "prod/db",
                "prod/db/test",
                "prod/web",
                "prod/web/linux",
                "team"
            ]
        );
        assert_eq!(choices.tags, ["alpha", "café", "cafe\u{301}", "Zulu"]);
    }
}
