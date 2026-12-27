//! Pure conflict-resolution planning and permission-mode restore helpers for ZMODEM uploads.

use std::collections::{HashMap, HashSet};
use std::future::Future;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverwriteAction {
    Overwrite,
    Skip,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverwriteDecision {
    pub action: OverwriteAction,
    pub apply_to_rest: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadPlan {
    pub offer_indices: Vec<usize>,
    pub remove_indices: Vec<usize>,
    pub aborted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteConflictProbe {
    pub dir: String,
    pub existing: Vec<String>,
    pub modes: HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModeRestore {
    pub path: String,
    pub mode: String,
}

fn is_valid_octal_mode(mode: &str) -> bool {
    matches!(mode.len(), 3 | 4) && mode.bytes().all(|b| matches!(b, b'0'..=b'7'))
}

pub trait OverwriteResolver {
    fn resolve<'a>(
        &'a mut self,
        filename: &'a str,
    ) -> impl Future<Output = anyhow::Result<OverwriteDecision>> + 'a;
}

struct FnResolver<F, Fut>(F, std::marker::PhantomData<Fut>);

impl<F, Fut> OverwriteResolver for FnResolver<F, Fut>
where
    F: FnMut(&str) -> Fut,
    Fut: Future<Output = anyhow::Result<OverwriteDecision>>,
{
    fn resolve<'a>(
        &'a mut self,
        filename: &'a str,
    ) -> impl Future<Output = anyhow::Result<OverwriteDecision>> + 'a {
        (self.0)(filename)
    }
}

/// Resolve per-file overwrite choices into an upload plan.
///
/// `resolve_decision` is awaited only for basenames present in `existing_list`,
/// in input order; `apply_to_rest: true` reuses that action for the remaining
/// conflicts. Returns original `names` indices so duplicate basenames keep
/// independent per-file identity.
pub async fn build_upload_plan<F, Fut>(
    names: &[String],
    existing_list: &[String],
    resolve_decision: F,
) -> anyhow::Result<UploadPlan>
where
    F: FnMut(&str) -> Fut,
    Fut: Future<Output = anyhow::Result<OverwriteDecision>>,
{
    let mut resolver = FnResolver(resolve_decision, std::marker::PhantomData);
    build_upload_plan_with(names, existing_list, &mut resolver).await
}

pub async fn build_upload_plan_with<R: OverwriteResolver>(
    names: &[String],
    existing_list: &[String],
    resolver: &mut R,
) -> anyhow::Result<UploadPlan> {
    let existing: HashSet<&str> = existing_list.iter().map(String::as_str).collect();
    let mut offer_indices = Vec::new();
    let mut remove_indices = Vec::new();
    let mut bulk_action: Option<OverwriteAction> = None;

    for (idx, name) in names.iter().enumerate() {
        if !existing.contains(name.as_str()) {
            offer_indices.push(idx);
            continue;
        }
        let action = if let Some(bulk) = bulk_action {
            bulk
        } else {
            let decision = resolver.resolve(name).await?;
            if decision.apply_to_rest && decision.action != OverwriteAction::Cancel {
                bulk_action = Some(decision.action);
            }
            decision.action
        };
        match action {
            OverwriteAction::Cancel => {
                return Ok(UploadPlan {
                    offer_indices: Vec::new(),
                    remove_indices: Vec::new(),
                    aborted: true,
                });
            }
            OverwriteAction::Overwrite => {
                remove_indices.push(idx);
                offer_indices.push(idx);
            }
            OverwriteAction::Skip => {}
        }
    }

    Ok(UploadPlan {
        offer_indices,
        remove_indices,
        aborted: false,
    })
}

/// Build deduplicated target paths for files scheduled for removal before overwrite.
pub fn removal_targets(dir: &str, names: &[String], remove_indices: &[usize]) -> Vec<String> {
    let base = dir.trim_end_matches('/');
    let mut seen = HashSet::new();
    let mut targets = Vec::new();
    for &idx in remove_indices {
        let Some(name) = names.get(idx) else {
            continue;
        };
        let target = format!("{base}/{name}");
        if seen.insert(target.clone()) {
            targets.push(target);
        }
    }
    targets
}

/// Resolve which overwritten files need their original Unix mode restored after `rz`
/// re-creates them under the remote umask (issue #1079).
fn build_mode_restores(
    dir: &str,
    names: &[String],
    remove_indices: &[usize],
    modes: &HashMap<String, String>,
) -> Vec<ModeRestore> {
    let base = dir.trim_end_matches('/');
    let mut seen = HashSet::new();
    let mut restores = Vec::new();
    for &idx in remove_indices {
        let Some(name) = names.get(idx) else {
            continue;
        };
        let Some(mode) = modes.get(name) else {
            continue;
        };
        if !is_valid_octal_mode(mode) {
            continue;
        }
        let target = format!("{base}/{name}");
        if seen.insert(target.clone()) {
            restores.push(ModeRestore {
                path: target,
                mode: mode.clone(),
            });
        }
    }
    restores
}

/// Filter `remove_indices` by accepted (non-skipped) original indices so a
/// duplicate-name `ZSKIP` never suppresses mode restore for an earlier accepted
/// overwrite.
pub fn accepted_mode_restores(
    dir: &str,
    names: &[String],
    remove_indices: &[usize],
    skipped_offer_indices: &[usize],
    modes: &HashMap<String, String>,
) -> Vec<ModeRestore> {
    if remove_indices.is_empty() {
        return Vec::new();
    }
    let skipped: HashSet<usize> = skipped_offer_indices.iter().copied().collect();
    let restore_indices: Vec<usize> = remove_indices
        .iter()
        .copied()
        .filter(|idx| !skipped.contains(idx))
        .collect();
    if restore_indices.is_empty() {
        return Vec::new();
    }
    build_mode_restores(dir, names, &restore_indices, modes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[tokio::test]
    async fn no_conflicts_offers_all_indices_removes_none_and_leaves_resolver_untouched() {
        let plan = build_upload_plan(&strings(&["a.txt", "b.txt"]), &[], |_name| async {
            panic!("resolver should not be called")
        })
        .await
        .unwrap();
        assert_eq!(
            plan,
            UploadPlan {
                offer_indices: vec![0, 1],
                remove_indices: Vec::new(),
                aborted: false,
            }
        );
    }

    #[tokio::test]
    async fn overwrite_a_conflict_both_removes_and_offers_index() {
        let plan = build_upload_plan(&strings(&["a.txt", "b.txt"]), &strings(&["b.txt"]), |_| async {
            Ok(OverwriteDecision {
                action: OverwriteAction::Overwrite,
                apply_to_rest: false,
            })
        })
        .await
        .unwrap();
        assert_eq!(
            plan,
            UploadPlan {
                offer_indices: vec![0, 1],
                remove_indices: vec![1],
                aborted: false,
            }
        );
    }

    #[tokio::test]
    async fn skip_a_conflict_omits_index_from_offer_and_remove() {
        let plan = build_upload_plan(&strings(&["a.txt", "b.txt"]), &strings(&["b.txt"]), |_| async {
            Ok(OverwriteDecision {
                action: OverwriteAction::Skip,
                apply_to_rest: false,
            })
        })
        .await
        .unwrap();
        assert_eq!(
            plan,
            UploadPlan {
                offer_indices: vec![0],
                remove_indices: Vec::new(),
                aborted: false,
            }
        );
    }

    #[tokio::test]
    async fn cancel_aborts_the_whole_transfer() {
        let plan = build_upload_plan(&strings(&["a.txt", "b.txt"]), &strings(&["b.txt"]), |_| async {
            Ok(OverwriteDecision {
                action: OverwriteAction::Cancel,
                apply_to_rest: false,
            })
        })
        .await
        .unwrap();
        assert_eq!(
            plan,
            UploadPlan {
                offer_indices: Vec::new(),
                remove_indices: Vec::new(),
                aborted: true,
            }
        );
    }

    #[tokio::test]
    async fn apply_to_rest_reuses_action_and_stops_prompting() {
        let mut calls = 0usize;
        let plan = build_upload_plan(
            &strings(&["a", "b", "c"]),
            &strings(&["a", "b", "c"]),
            |_| {
                calls += 1;
                async {
                    Ok(OverwriteDecision {
                        action: OverwriteAction::Overwrite,
                        apply_to_rest: true,
                    })
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(
            plan,
            UploadPlan {
                offer_indices: vec![0, 1, 2],
                remove_indices: vec![0, 1, 2],
                aborted: false,
            }
        );
    }

    #[tokio::test]
    async fn only_conflicting_files_invoke_resolver_in_order() {
        let mut seen = Vec::new();
        let plan = build_upload_plan(
            &strings(&["a", "b", "c"]),
            &strings(&["b"]),
            |name| {
                seen.push(name.to_owned());
                async {
                    Ok(OverwriteDecision {
                        action: OverwriteAction::Skip,
                        apply_to_rest: false,
                    })
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(seen, strings(&["b"]));
        assert_eq!(plan.offer_indices, vec![0, 2]);
        assert!(plan.remove_indices.is_empty());
    }

    #[tokio::test]
    async fn duplicate_basenames_keep_independent_per_file_decisions() {
        let actions = [OverwriteAction::Skip, OverwriteAction::Overwrite];
        let mut i = 0usize;
        let plan = build_upload_plan(
            &strings(&["x.txt", "x.txt"]),
            &strings(&["x.txt"]),
            |_| {
                let action = actions[i];
                i += 1;
                async move {
                    Ok(OverwriteDecision {
                        action,
                        apply_to_rest: false,
                    })
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(
            plan,
            UploadPlan {
                offer_indices: vec![1],
                remove_indices: vec![1],
                aborted: false,
            }
        );
    }

    #[test]
    fn build_mode_restores_maps_overwritten_files_to_captured_modes() {
        let modes = HashMap::from([("a.sh".to_owned(), "755".to_owned())]);
        assert_eq!(
            build_mode_restores("/home/u", &strings(&["a.sh", "b.txt"]), &[0], &modes),
            vec![ModeRestore {
                path: "/home/u/a.sh".into(),
                mode: "755".into(),
            }]
        );
    }

    #[test]
    fn build_mode_restores_skips_missing_and_invalid_modes() {
        let modes = HashMap::from([
            ("a".to_owned(), "644".to_owned()),
            ("bad_digit".to_owned(), "888".to_owned()),
            ("short".to_owned(), "77".to_owned()),
            ("long".to_owned(), "00755".to_owned()),
            ("sym".to_owned(), "rwxr-xr-x".to_owned()),
            ("suid".to_owned(), "4755".to_owned()),
        ]);
        assert_eq!(
            build_mode_restores(
                "/srv",
                &strings(&["a", "b", "bad_digit", "short", "long", "sym", "suid"]),
                &[0, 1, 2, 3, 4, 5, 6],
                &modes
            ),
            vec![
                ModeRestore {
                    path: "/srv/a".into(),
                    mode: "644".into(),
                },
                ModeRestore {
                    path: "/srv/suid".into(),
                    mode: "4755".into(),
                },
            ]
        );
    }

    #[test]
    fn build_mode_restores_strips_trailing_slashes_and_dedupes_duplicate_basenames() {
        let modes = HashMap::from([("x".to_owned(), "600".to_owned())]);
        assert_eq!(
            build_mode_restores("/srv//", &strings(&["x", "x"]), &[0, 1], &modes),
            vec![ModeRestore {
                path: "/srv/x".into(),
                mode: "600".into(),
            }]
        );
        assert_eq!(
            build_mode_restores("/", &strings(&["x"]), &[0], &modes),
            vec![ModeRestore {
                path: "/x".into(),
                mode: "600".into(),
            }]
        );
    }

    #[test]
    fn accepted_mode_restores_tracks_skipped_offers_by_index_for_duplicate_basenames() {
        let modes = HashMap::from([("x.txt".to_owned(), "600".to_owned())]);
        let names = strings(&["x.txt", "x.txt"]);
        assert_eq!(
            accepted_mode_restores("/home/u", &names, &[0, 1], &[1], &modes),
            vec![ModeRestore {
                path: "/home/u/x.txt".into(),
                mode: "600".into(),
            }]
        );
        assert!(accepted_mode_restores("/home/u", &names, &[0, 1], &[0, 1], &modes).is_empty());
    }

    #[test]
    fn removal_targets_strips_trailing_slashes_and_dedupes() {
        assert_eq!(
            removal_targets("/srv//", &strings(&["x.txt", "x.txt", "y.txt"]), &[0, 1, 2]),
            strings(&["/srv/x.txt", "/srv/y.txt"])
        );
    }
}
