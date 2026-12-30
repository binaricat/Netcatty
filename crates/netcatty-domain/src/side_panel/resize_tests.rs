use super::*;

#[test]
fn compressed_nested_side_panel_has_one_valid_resize_position() {
    let pane = |id: &str, tool| SidePanelNode::Pane {
        id: id.to_owned(),
        tool: SidePanelTool::Builtin(tool),
    };
    let split = |id: &str, a, b| SidePanelNode::Split {
        id: id.to_owned(),
        direction: SplitDirection::Vertical,
        children: vec![a, b],
        sizes: vec![0.5, 0.5],
    };
    let tree = split(
        "root",
        split(
            "nested",
            pane("a", BuiltinSidePanelTool::History),
            pane("b", BuiltinSidePanelTool::Notes),
        ),
        pane("c", BuiltinSidePanelTool::Sftp),
    );
    // 153px previously produced (0.66804981, 0.66804975).
    for length in 1..=241 {
        let (lo, hi) = get_side_panel_split_resize_bounds(&tree, 0, 1., length as f32).unwrap();
        assert_eq!(lo, hi);
        assert!((lo - 161. / 241.).abs() < 0.000001);
    }
    let (lo, hi) = get_side_panel_split_resize_bounds(&tree, 0, 1., 300.).unwrap();
    assert!((lo * 300. - 161.).abs() < 0.001);
    assert!(((1. - hi) * 300. - 80.).abs() < 0.001);
}
