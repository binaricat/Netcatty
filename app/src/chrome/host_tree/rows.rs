use super::*;
use netcatty_domain::host_tree::{
    HostGroupNode, HostGroupTree,
    order::{TreeSurface, group_sibling_ranks, sort_hosts_by_saved_order},
};
use netcatty_domain::models::Host;
use netcatty_domain::vault_search::VaultSearch;
use std::collections::HashMap;

pub(super) enum Row<'a> {
    Group {
        path: String,
        name: String,
        depth: usize,
        expanded: bool,
        has_children: bool,
    },
    Host {
        host: &'a HostEntry,
        domain: Option<&'a Host>,
        depth: usize,
    },
}

pub(super) fn visible_rows<'a>(
    groups: &'a [HostGroup],
    ungrouped: &'a [HostEntry],
    stored: &'a [Host],
    custom_groups: &[String],
    group_configs: &[netcatty_domain::models::GroupConfig],
    expanded: &HashSet<String>,
    query: &str,
    tags: &HashSet<String>,
    editing: Option<&str>,
) -> Vec<Row<'a>> {
    let filter = !query.trim().is_empty() || !tags.is_empty();
    // TerminalHostTreeSidebar searches plain text, including the username and
    // notes. Only the Vault search box interprets proto: as a protocol filter.
    let search = (!query.trim().is_empty()).then(|| VaultSearch::for_picker(query));
    let domain: HashMap<_, _> = stored.iter().map(|h| (h.id.as_str(), h)).collect();
    let matches_tags =
        |host: &HostEntry| tags.is_empty() || host.tags.iter().any(|tag| tags.contains(tag));
    let rank = group_sibling_ranks(
        custom_groups,
        group_configs,
        stored
            .iter()
            .filter(|h| tags.is_empty() || h.tags.iter().any(|tag| tags.contains(tag)))
            .filter_map(|h| h.group.as_deref()),
        TreeSurface::Terminal,
    );
    // buildHostGroupTree orders root hosts after the tag filter. The terminal
    // flattener orders the surviving siblings again *after* the text filter.
    let mut root_hosts: Vec<_> = ungrouped.iter().filter(|h| matches_tags(h)).collect();
    sort_hosts_by_saved_order(
        &mut root_hosts,
        |host| domain.get(host.id.as_str()).and_then(|record| record.order),
        |host| (&host.label, &host.id),
    );
    let mut entries = HashMap::new();
    let ids = groups
        .iter()
        .flat_map(|g| {
            g.hosts
                .iter()
                .filter(|h| matches_tags(h))
                .map(move |h| (h, Some(g.path.as_str())))
        })
        .chain(root_hosts.into_iter().map(|h| (h, None)))
        .filter_map(|(h, group)| {
            let stored = domain.get(h.id.as_str()).copied();
            if let Some(search) = &search {
                let matches = match stored {
                    Some(record) => search.matches(record),
                    None => search.matches_fields(
                        &h.label, &h.hostname, group, &h.tags, &h.username, h.notes.as_deref(),
                    ),
                };
                if !matches {
                    return None;
                }
            }
            entries.insert(h.id.as_str(), (h, stored));
            Some((h.id.as_str(), group))
        });
    let tree = HostGroupTree::from_grouped_ids(
        ids,
        custom_groups
            .iter()
            .filter(|_| !filter)
            .map(String::as_str)
            .chain(editing),
    );
    let host_rows = |ids: &[String], depth| {
        let mut selected = ids
            .iter()
            .filter_map(|id| entries.get(id.as_str()).copied())
            .collect::<Vec<_>>();
        sort_hosts_by_saved_order(
            &mut selected,
            |(_, record)| record.and_then(|h| h.order),
            |(host, _)| (&host.label, &host.id),
        );
        selected.into_iter().map(move |(host, domain)| Row::Host {
            host,
            domain,
            depth,
        })
    };
    let ordered = |mut nodes: Vec<HostGroupNode>| {
        nodes.sort_by_key(|n| rank.get(&n.path).copied().unwrap_or(usize::MAX));
        nodes.into_iter().rev()
    };
    let mut rows = Vec::new();
    let mut stack: Vec<_> = ordered(tree.root_children.into_values().collect())
        .map(|n| (n, 0))
        .collect();
    while let Some((node, depth)) = stack.pop() {
        let open = filter || expanded.contains(&node.path);
        rows.push(Row::Group {
            path: node.path,
            name: node.name,
            depth,
            expanded: open,
            has_children: !node.host_ids.is_empty() || !node.children.is_empty(),
        });
        if open {
            rows.extend(host_rows(&node.host_ids, depth + 1));
            stack.extend(ordered(node.children.into_values().collect()).map(|n| (n, depth + 1)));
        }
    }
    rows.extend(host_rows(&tree.ungrouped_host_ids, 0));
    rows
}
