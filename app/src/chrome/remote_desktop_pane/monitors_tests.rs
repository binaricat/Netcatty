use super::*;
#[::core::prelude::v1::test]
fn rdp_retina_and_monitor_viewport_match_server_geometry() {
    let main = dynamic(1311.9, 800., 3.);
    assert_eq!(
        (main.width, main.height, main.scale_factor),
        (2622, 1600, 200)
    );
    assert_eq!(dynamic(3100., 1800., 2.).width, 3840);
    let screen = |x| Bounds::new(point(px(x), px(0.)), size(px(1280.), px(900.)));
    let entries = arrange(vec![(screen(0.), true), (screen(-1280.), false)], 1.);
    assert_eq!((entries[0].left, entries[1].left), (-1280, 0));
    let right = ActiveMonitorSelection::Index(1);
    assert_eq!(viewport(&entries, right, (2560, 900)).unwrap().left, 1280);
    assert_eq!(viewport(&entries, right, (1280, 900)), None);
    assert_eq!(
        viewport(&entries, ActiveMonitorSelection::All, (2560, 900)),
        None
    );
    let many = arrange(vec![(screen(0.), false); 20], 2.);
    assert_eq!(many.len(), 16);
    assert!(many.iter().map(|m| m.width).sum::<u32>() <= 8192);
}
