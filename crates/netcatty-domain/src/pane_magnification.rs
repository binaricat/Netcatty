//! Port of `domain/paneMagnification.ts`: which pane a Quick Switcher magnify action targets.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneMagnifyTarget {
    Terminal(String),
    SidePanel(String),
}

pub fn can_magnify_pane_surface(terminal_pane_count: usize, side_panel_pane_count: usize) -> bool {
    terminal_pane_count + side_panel_pane_count >= 2
}

pub fn resolve_pane_magnify_candidate(
    terminal_ids: &[&str],
    side_panel_ids: &[&str],
    focused_terminal: Option<&str>,
    last: Option<&PaneMagnifyTarget>,
) -> Option<PaneMagnifyTarget> {
    if !can_magnify_pane_surface(terminal_ids.len(), side_panel_ids.len()) {
        return None;
    }
    let focused_is_valid = focused_terminal.filter(|id| terminal_ids.contains(id));
    if let Some(last) = last {
        match last {
            PaneMagnifyTarget::SidePanel(id) if side_panel_ids.contains(&id.as_str()) => {
                return Some(last.clone());
            }
            PaneMagnifyTarget::Terminal(id) if terminal_ids.contains(&id.as_str()) => {
                return Some(PaneMagnifyTarget::Terminal(
                    focused_is_valid.unwrap_or(id.as_str()).to_owned(),
                ));
            }
            _ => {}
        }
    }
    if let Some(id) = focused_is_valid {
        return Some(PaneMagnifyTarget::Terminal(id.to_owned()));
    }
    if let Some(id) = terminal_ids.first() {
        return Some(PaneMagnifyTarget::Terminal((*id).to_owned()));
    }
    side_panel_ids
        .first()
        .map(|id| PaneMagnifyTarget::SidePanel((*id).to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal(id: &str) -> PaneMagnifyTarget {
        PaneMagnifyTarget::Terminal(id.to_owned())
    }

    fn side(id: &str) -> PaneMagnifyTarget {
        PaneMagnifyTarget::SidePanel(id.to_owned())
    }

    #[test]
    fn a_single_surface_pane_cannot_magnify() {
        assert!(!can_magnify_pane_surface(1, 0));
        assert!(can_magnify_pane_surface(1, 1));
        assert_eq!(resolve_pane_magnify_candidate(&["a"], &[], Some("a"), None), None);
    }

    #[test]
    fn side_panel_pane_counts_toward_the_threshold() {
        assert_eq!(
            resolve_pane_magnify_candidate(&["a"], &["p"], Some("a"), None),
            Some(terminal("a")),
        );
        assert_eq!(
            resolve_pane_magnify_candidate(&[], &["p", "q"], None, None),
            Some(side("p")),
        );
    }

    #[test]
    fn last_side_panel_target_wins_when_still_present() {
        assert_eq!(
            resolve_pane_magnify_candidate(&["a", "b"], &["p"], Some("a"), Some(&side("p"))),
            Some(side("p")),
        );
    }

    #[test]
    fn stale_last_side_panel_target_falls_back_to_focused_terminal() {
        assert_eq!(
            resolve_pane_magnify_candidate(&["a", "b"], &[], Some("b"), Some(&side("gone"))),
            Some(terminal("b")),
        );
    }

    #[test]
    fn last_terminal_target_uses_the_focused_terminal_when_valid() {
        assert_eq!(
            resolve_pane_magnify_candidate(&["a", "b"], &["p"], Some("b"), Some(&terminal("a"))),
            Some(terminal("b")),
        );
        assert_eq!(
            resolve_pane_magnify_candidate(&["a", "b"], &["p"], Some("gone"), Some(&terminal("a"))),
            Some(terminal("a")),
        );
    }

    #[test]
    fn without_a_last_target_the_focused_terminal_then_the_first_pane_is_used() {
        assert_eq!(
            resolve_pane_magnify_candidate(&["a", "b"], &[], Some("b"), None),
            Some(terminal("b")),
        );
        assert_eq!(
            resolve_pane_magnify_candidate(&["a", "b"], &[], None, None),
            Some(terminal("a")),
        );
    }
}
