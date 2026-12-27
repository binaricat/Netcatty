#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

pub(super) struct OnlineWatch(platform::OnlineWatch);

impl OnlineWatch {
    pub(super) fn start() -> Option<Self> {
        platform::watch().map(Self)
    }

    pub(super) fn take_online(&mut self) -> bool {
        self.0.take_online()
    }
}
