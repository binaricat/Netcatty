use super::*;
mod placement;
use crate::chrome::side_panel::state::{TmuxDetails, TmuxPrompt};

#[cfg(all(test, feature = "ui-tests"))]
#[derive(Default)]
pub(super) struct TmuxPollProbe(pub(super) Option<TmuxReceipt>);

#[cfg(all(test, feature = "ui-tests"))]
impl Global for TmuxPollProbe {}

#[cfg(all(test, feature = "ui-tests"))]
pub(super) struct TmuxReceipt {
    pub(super) ready: std::rc::Rc<std::cell::Cell<Option<u64>>>,
    pub(super) release: futures::channel::oneshot::Receiver<()>,
    pub(super) applied: std::rc::Rc<std::cell::Cell<bool>>,
    pub(super) exited: futures::channel::oneshot::Sender<u64>,
}

pub(super) fn popup_frame_for_system_panel(
    source_bounds: Bounds<Pixels>,
    work_area: Bounds<Pixels>,
    avoid: Option<Bounds<Pixels>>,
) -> Bounds<Pixels> {
    placement::popup_frame(source_bounds, work_area, avoid)
}

mod polling;
mod sessions;
mod actions;

#[cfg(test)]
#[path = "system_tmux/system_tmux_tests.rs"]
mod system_tmux_tests;
