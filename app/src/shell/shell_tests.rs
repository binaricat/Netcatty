use super::group_path_for_host;
use crate::model::{SFTP_TAB_ID, VAULT_TAB_ID, sample_host_groups, sample_tabs};

#[test]
fn vnc_tab_resolves_parent_group_for_host_tree_auto_expand() {
    let groups = sample_host_groups();
    let tabs = sample_tabs();
    let vnc_tab = tabs
        .iter()
        .find(|t| t.id == "tab-host-kvm-desktop-01")
        .expect("VNC sample tab");
    let host_id = vnc_tab.host_id.as_deref().expect("VNC tab host_id");
    assert_eq!(group_path_for_host(&groups, host_id), Some("Homelab"));
    assert_eq!(group_path_for_host(&groups, "host-win-jump-01"), None);
}

#[test]
fn shortcut_tab_slots_resolve_root_and_work_tabs() {
    let tabs = sample_tabs();
    let targets = |shell_only, show_sftp| crate::chrome::top_tabs::shortcut_tabs(
        tabs.iter().map(|t|t.id.as_str()).chain(["editor:text"]), shell_only, show_sftp);
    let all = targets(false,true);
    assert_eq!(all[0], VAULT_TAB_ID);
    assert_eq!(all[1], SFTP_TAB_ID);
    assert_eq!(all[2], tabs[0].id);
    assert_eq!(targets(false,false)[1], tabs[0].id);
    assert_eq!(targets(true,true)[0], tabs[0].id);
    assert!(targets(true,false).contains(&"editor:text".to_owned()));
    assert!(all.len() <= 9);
}
