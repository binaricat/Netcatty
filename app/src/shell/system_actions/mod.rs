//! Live System Manager actions for Processes, Services, Docker/Podman/nerdctl, and Kubernetes.
//!
//! Mirrors official `ProcessManagerTab.tsx`, `ServicesManagerTab.tsx`, `DockerManagerTab.tsx`,
//! `DockerContainersPanel.tsx`, `DockerImagesPanel.tsx`, `KubernetesPodsPanel.tsx`, and
//! `openInteractiveTerminal.ts`.

use super::*;
use crate::chrome::side_panel::state::{
    SystemConfirmAction, SystemDockerContainerOp, SystemKubeContainerPicker, SystemKubePodOp,
    SystemManagerTab, SystemSessionState,
};
use netcatty_transport::system_manager::{
    ContainerImageAction, ContainerRuntime, KubectlOp, PopupShell, RichDockerAction,
    build_container_exec_shell_command, build_container_logs_command,
    build_kubectl_describe_command, build_kubectl_exec_shell_command, build_kubectl_logs_command,
};

pub(super) struct SystemCommandPopup {
    pub(super) terminal: Entity<netcatty_terminal::TerminalView>,
    pub(super) lock: SecondaryWindowLock,
    pub(super) title: String,
}

impl Render for SystemCommandPopup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(screen) = self.lock.render_if_locked(window, cx) {
            super::sync_window_title("Netcatty", window, cx);
            return screen;
        }
        super::sync_window_title(&self.title, window, cx);
        self.lock
            .track_activity(div().size_full().flex().flex_col())
            .child(div().flex_1().min_h_0().child(self.terminal.clone()))
            .into_any_element()
    }
}


mod dispatch_a;
mod dispatch_b;
mod note_navigation;

#[cfg(test)]
#[path = "system_actions_tests.rs"]
mod system_actions_tests;
