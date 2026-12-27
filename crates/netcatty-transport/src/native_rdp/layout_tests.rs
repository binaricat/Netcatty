use super::*;
#[test]
fn desktop_layout_preserves_signed_positions_and_dpi_and_obeys_server_limit() {
    let primary = DesktopMonitor {
        left: 0,
        top: 0,
        width: 1920,
        height: 1080,
        is_primary: true,
        scale_factor: 200,
    };
    let other = DesktopMonitor {
        left: -1280,
        width: 1280,
        scale_factor: 100,
        is_primary: false,
        ..primary
    };
    let layout = build(&[other, primary]).unwrap();
    assert_eq!(effective(&layout), vec![other, primary]);
    let fitted = layout
        .fit_to_capabilities(
            &ironrdp_displaycontrol::pdu::DisplayControlCapabilities::single_monitor(),
        )
        .unwrap();
    assert_eq!(effective(&fitted), vec![primary]);
    assert!(build(&[primary, primary]).is_none());
    assert!(build(&[]).is_none());
}
