//! Saved host and sibling group order shared by Vault and the terminal tree.

use super::ancestor_group_paths;
use crate::{collation::compare, models::GroupConfig};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

/// sortByVaultOrder snapshots missing ranks from the current input, then compares
/// labels and finally IDs on a tie. Rendering and reordering use the same rule.
pub fn sort_hosts_by_saved_order<T>(
    items: &mut Vec<T>,
    order: impl Fn(&T) -> Option<i64>,
    label_and_id: impl Fn(&T) -> (&str, &str),
) {
    if items.len() < 2 {
        return;
    }
    let mut ranked: Vec<_> = items
        .drain(..)
        .enumerate()
        .map(|(index, item)| (order(&item).unwrap_or((index as i64 + 1) * 1000), item))
        .collect();
    ranked.sort_by(|(left, a), (right, b)| {
        left.cmp(right).then_with(|| {
            let (label_a, id_a) = label_and_id(a);
            let (label_b, id_b) = label_and_id(b);
            compare(label_a, label_b).then_with(|| compare(id_a, id_b))
        })
    });
    items.extend(ranked.into_iter().map(|(_, item)| item));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TreeSurface {
    Vault,
    /// Grid and list sort each folder once, including at the root.
    VaultCards,
    Terminal,
}

// Object.values enumerates canonical JavaScript array-index keys before other keys.
fn object_index(name: &str) -> u32 {
    name.parse::<u32>()
        .ok()
        .filter(|v| v.to_string() == name)
        .unwrap_or(u32::MAX)
}

pub fn group_sibling_ranks<'a>(
    custom: &'a [String],
    configs: &[GroupConfig],
    host_paths: impl IntoIterator<Item = &'a str>,
    surface: TreeSurface,
) -> HashMap<String, usize> {
    let saved: HashMap<_, _> = configs
        .iter()
        .filter_map(|c| c.order.map(|o| (c.path.as_str(), o)))
        .collect();
    // sortVaultStringsByOrder loads explicit groups first, then names. On a
    // duplicate saved value the original places the later custom entry first.
    let mut custom: Vec<_> = custom.iter().enumerate().collect();
    custom.sort_by(
        |(ia, a), (ib, b)| match (saved.get(a.as_str()), saved.get(b.as_str())) {
            (Some(x), Some(y)) => x.cmp(y).then_with(|| ib.cmp(ia)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => compare(a, b),
        },
    );
    let mut seen = HashSet::new();
    let mut siblings = HashMap::<String, Vec<String>>::new();
    for path in custom
        .into_iter()
        .map(|(_, p)| p.as_str())
        .chain(host_paths)
    {
        if seen.contains(path) {
            continue;
        }
        for ancestor in ancestor_group_paths(path) {
            if seen.insert(ancestor.clone()) {
                let parent = ancestor.rsplit_once('/').map_or("", |(parent, _)| parent);
                siblings
                    .entry(parent.to_owned())
                    .or_default()
                    .push(ancestor);
            }
        }
    }
    let mut ranks = HashMap::new();
    for (parent, mut children) in siblings {
        let index = |path: &String| object_index(path.rsplit('/').next().unwrap_or(path));
        children.sort_by_key(index);
        let mut indexed: Vec<_> = children.into_iter().enumerate().collect();
        indexed.sort_by(
            |(ia, a), (ib, b)| match (saved.get(a.as_str()), saved.get(b.as_str())) {
                (Some(x), Some(y)) => x.cmp(y).then_with(|| {
                    // Vault re-sorts its already sorted roots in HostTreeView.
                    if surface == TreeSurface::Vault && parent.is_empty() {
                        ia.cmp(ib)
                    } else {
                        ib.cmp(ia)
                    }
                }),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => ia.cmp(ib),
            },
        );
        if surface == TreeSurface::Terminal && !parent.is_empty() {
            // buildHostGroupTree puts sorted children back into an object.
            indexed.sort_by_key(|(_, path)| index(path));
        }
        ranks.extend(
            indexed
                .into_iter()
                .enumerate()
                .map(|(rank, (_, path))| (path, rank)),
        );
    }
    ranks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_hosts_keep_their_input_slots_among_saved_ranks() {
        let mut hosts = vec![
            (None, "Zulu", "legacy-first"),
            (Some(3500), "Alpha", "late"),
            (None, "Beta", "legacy-third"),
            (Some(500), "Zulu", "early"),
            (Some(2000), "Zulu", "middle"),
        ];
        sort_hosts_by_saved_order(&mut hosts, |h| h.0, |h| (h.1, h.2));
        assert_eq!(
            hosts.iter().map(|h| h.2).collect::<Vec<_>>(),
            ["early", "legacy-first", "middle", "legacy-third", "late"]
        );
    }

    #[test]
    fn equal_host_ranks_compare_labels_then_ids() {
        let mut hosts = vec![("Beta", "a"), ("Alpha", "c"), ("Alpha", "b")];
        sort_hosts_by_saved_order(&mut hosts, |_| Some(10), |h| *h);
        assert_eq!(hosts, [("Alpha", "b"), ("Alpha", "c"), ("Beta", "a")]);
    }

    #[test]
    fn each_parent_ranks_its_own_children_on_both_surfaces() {
        let configs = [
            ("East", 90),
            ("West", 80),
            ("East/A", 1),
            ("East/B", 2),
            ("West/A", 4),
            ("West/B", 3),
        ]
        .map(|(path, order)| GroupConfig {
            path: path.into(),
            order: Some(order),
            ..Default::default()
        });
        let custom = ["East", "West", "East/Legacy"].map(String::from);
        for surface in [TreeSurface::Vault, TreeSurface::Terminal] {
            let ranks = group_sibling_ranks(
                &custom,
                &configs,
                ["East/B", "West/A", "East/A", "West/B", "East/B", "Old"],
                surface,
            );
            assert_eq!(ranks.len(), 8);
            assert_eq!([ranks["West"], ranks["East"], ranks["Old"]], [0, 1, 2]);
            assert_eq!(
                [ranks["East/A"], ranks["East/B"], ranks["East/Legacy"]],
                [0, 1, 2]
            );
            assert_eq!([ranks["West/B"], ranks["West/A"]], [0, 1]);
        }
    }
}
