use super::*;

#[cfg(test)]
mod corner_tests {
    use super::*;

    fn nested() -> SplitWorkspaceNode {
        SplitWorkspaceNode::Split {
            id: "root".into(),
            direction: SplitDirection::Horizontal,
            sizes: vec![1., 1.],
            children: vec![
                SplitWorkspaceNode::pane("s-left"),
                SplitWorkspaceNode::Split {
                    id: "right-col".into(),
                    direction: SplitDirection::Vertical,
                    sizes: vec![1., 1.],
                    children: vec![
                        SplitWorkspaceNode::pane("s-top-right"),
                        SplitWorkspaceNode::pane("s-bottom-right"),
                    ],
                },
            ],
        }
    }

    #[::core::prelude::v1::test]
    fn restored_weights_drive_nested_rects_and_dividers_at_any_scale() {
        for (sizes, left) in [
            (vec![0.001, 0.003], 0.25),
            (vec![1., 3.], 0.25),
            (vec![3.], 0.5),
            (vec![f32::NAN, 1.], 0.5),
        ] {
            let mut root = nested();
            let SplitWorkspaceNode::Split { sizes: outer, children, .. } = &mut root else {
                unreachable!()
            };
            *outer = sizes;
            let SplitWorkspaceNode::Split { sizes: inner, .. } = &mut children[1] else {
                unreachable!()
            };
            *inner = vec![0.001, 0.003];

            let rects = root.compute_pane_rects();
            assert_eq!(rects[0].1.w, left);
            assert_eq!(rects[1].1.x, left);
            assert_eq!(rects[2].1.y, 0.25);
            assert_eq!(root.find_split_rect("right-col").unwrap().x, left);
            assert_eq!(root.find_split_pair_sizes("root", 0), Some((left, 1. - left)));
            let handles = root.compute_split_handles();
            assert_eq!(handles.iter().find(|h| h.split_id == "root").unwrap().rect.x, left);
            assert_eq!(handles.iter().find(|h| h.split_id == "right-col").unwrap().rect.y, 0.25);
        }
    }

    #[::core::prelude::v1::test]
    fn absent_split_sizes_restore_as_equal_shares() {
        let mut saved = serde_json::to_value(nested()).unwrap();
        saved.as_object_mut().unwrap().remove("sizes");
        let root: SplitWorkspaceNode = serde_json::from_value(saved).unwrap();
        assert_eq!(root.compute_pane_rects(), nested().compute_pane_rects());
    }

    #[::core::prelude::v1::test]
    fn split_direction_domain_conversion_inverts_horizontal_and_vertical() {
        use netcatty_domain::workspace::SplitDirection as DomainDir;
        assert_eq!(SplitDirection::Horizontal.to_domain(), DomainDir::Vertical);
        assert_eq!(SplitDirection::Vertical.to_domain(), DomainDir::Horizontal);
        assert_eq!(SplitDirection::from_domain(DomainDir::Vertical), SplitDirection::Horizontal);
        assert_eq!(SplitDirection::from_domain(DomainDir::Horizontal), SplitDirection::Vertical);
    }

    #[::core::prelude::v1::test]
    fn pane_edges_follow_nested_side_by_side_and_stacked_splits() {
        let root = nested();
        assert_eq!(
            workspace_pane_edges(&root, "s-left"),
            WorkspacePaneEdges { left: true, right: false, top: true, bottom: true }
        );
        assert_eq!(
            workspace_pane_edges(&root, "s-top-right"),
            WorkspacePaneEdges { left: false, right: true, top: true, bottom: false }
        );
        assert_eq!(
            workspace_pane_edges(&root, "s-bottom-right"),
            WorkspacePaneEdges { left: false, right: true, top: false, bottom: true }
        );
        assert_eq!(workspace_pane_edges(&root, "missing"), WorkspacePaneEdges::default());
    }

    #[::core::prelude::v1::test]
    fn corner_radii_follow_compose_dock_tree_and_focus_mode() {
        let radius = WorkspaceCornerRadii::window_radius(true, false);
        assert_eq!(radius, px(10.));
        assert_eq!(WorkspaceCornerRadii::window_radius(false, false), px(0.));
        assert_eq!(WorkspaceCornerRadii::window_radius(true, true), px(0.));
        let open = |dock| WorkspaceCornerContext {
            window_radius: radius,
            compose_open: false,
            focus_mode: false,
            host_tree_open: false,
            dock: Some(dock),
        };
        let clear = WorkspaceCornerRadii::resolve(WorkspaceCornerContext {
            window_radius: radius,
            compose_open: false,
            focus_mode: false,
            host_tree_open: false,
            dock: None,
        });
        assert_eq!((clear.bottom_left, clear.bottom_right), (px(10.), px(10.)));
        let tree = WorkspaceCornerRadii::resolve(WorkspaceCornerContext {
            host_tree_open: true,
            dock: None,
            ..open(WorkspaceDockEdge::Left)
        });
        assert_eq!((tree.bottom_left, tree.bottom_right), (px(0.), px(10.)));
        let right = WorkspaceCornerRadii::resolve(open(WorkspaceDockEdge::Right));
        assert_eq!((right.bottom_left, right.bottom_right), (px(10.), px(0.)));
        let left = WorkspaceCornerRadii::resolve(open(WorkspaceDockEdge::Left));
        assert_eq!((left.bottom_left, left.bottom_right), (px(0.), px(10.)));
        let bottom = WorkspaceCornerRadii::resolve(open(WorkspaceDockEdge::Bottom));
        assert_eq!((bottom.bottom_left, bottom.bottom_right), (px(0.), px(0.)));
        let compose = WorkspaceCornerRadii::resolve(WorkspaceCornerContext {
            compose_open: true,
            dock: None,
            ..open(WorkspaceDockEdge::Left)
        });
        assert_eq!((compose.bottom_left, compose.bottom_right), (px(0.), px(0.)));
        let focus = WorkspaceCornerRadii::resolve(WorkspaceCornerContext {
            focus_mode: true,
            dock: None,
            ..open(WorkspaceDockEdge::Left)
        });
        assert_eq!((focus.bottom_left, focus.bottom_right), (px(0.), px(10.)));
        let corners = focus_border_corners(
            workspace_pane_edges(&nested(), "s-bottom-right"),
            clear,
        );
        assert_eq!(corners.bottom_left, px(0.));
        assert_eq!(corners.bottom_right, px(10.));
    }

    #[test]
    fn drop_zone_ties_go_horizontal_like_electron() {
        // Exact centre of a pane: Electron ties and splits horizontally (bottom).
        assert_eq!(drop_zone_for_normalized_point(0.5, 0.5), SplitDropPosition::Bottom);
        assert_eq!(drop_zone_for_normalized_point(0.5, 0.25), SplitDropPosition::Top);
        // Quantised pointer positions around the centre still tie.
        assert_eq!(drop_zone_for_normalized_point(0.499_977, 0.500_007_6), SplitDropPosition::Bottom);
        assert_eq!(drop_zone_for_normalized_point(0.500_007_6, 0.499_977), SplitDropPosition::Bottom);
        // Measured Electron cases: (840,554) and (842,554) right, (840,556) bottom.
        assert_eq!(drop_zone_for_normalized_point(0.6, 0.599_5), SplitDropPosition::Right);
        assert_eq!(drop_zone_for_normalized_point(0.601_4, 0.599_5), SplitDropPosition::Right);
        assert_eq!(drop_zone_for_normalized_point(0.6, 0.601_9), SplitDropPosition::Bottom);
        assert_eq!(drop_zone_for_normalized_point(0.2, 0.5), SplitDropPosition::Left);
        assert_eq!(drop_zone_for_normalized_point(0.5, 0.8), SplitDropPosition::Bottom);
    }

    #[test]
    fn cubic_bezier_easing_matches_the_css_curve() {
        // Electron's `transition-all` default: cubic-bezier(0.4, 0, 0.2, 1).
        let ease = cubic_bezier_easing(0.4, 0.0, 0.2, 1.0);
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        // Solving 1.6t³ − 1.8t² + 1.2t = 0.5 gives t ≈ 0.6933, and y = 3t² − 2t³ ≈ 0.7755.
        assert!((ease(0.5) - 0.7755).abs() < 0.002, "ease(0.5) = {}", ease(0.5));
        assert!(ease(0.25) < ease(0.5) && ease(0.5) < ease(0.75));

        let linear = cubic_bezier_easing(0.0, 0.0, 1.0, 1.0);
        for x in [0.1, 0.3, 0.7, 0.9] {
            assert!((linear(x) - x).abs() < 1e-3, "linear({x}) = {}", linear(x));
        }
    }
}

#[cfg(feature = "ui-tests")]
#[path = "focus_sidebar_tests.rs"]
mod focus_sidebar_tests;

#[cfg(feature = "ui-tests")]
#[path = "focus_key_tests.rs"]
mod focus_key_tests;
