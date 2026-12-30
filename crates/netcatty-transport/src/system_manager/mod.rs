//! Remote & local OS inspection probes implementing `SystemManagerService`
//! and full 1:1 backend parity with official `electron/bridges/systemManager/*.cjs`,
//! `electron/bridges/systemManagerBridge.cjs`, and `domain/systemManager/containerRuntime.shared.cjs`
//! + `tmuxShell.ts`:
//! - Exec health & per-session serialization queue + single-channel bastion guard
//! - Capabilities probe (`docker`/`podman`/`nerdctl`/`kubectl`/`nvidia-smi`/`npu-smi`/`ss`/`netstat`/`lsof`/`systemctl`)
//! - Processes (`ps` CentOS 7 compatible + BusyBox `top`/`ps ww`/`ps`, `ALLOWED_SIGNALS` + `renice`, Windows `Stop-Process`)
//! - OSC 7 tracking setup
//! - Tmux (`tmuxEnv` + `tmuxOps` + `tmuxShell`: version-gated formats, socket discovery, 8-variant `list-windows`, `list-panes`, `list-clients`, all 11 actions)
//! - Containers (`docker`/`podman`/`nerdctl` multi-runtime, 3-stage sudo fallback, JSON array/NDJSON parsing, Podman port/network/image formatting, inspect summaries, 8 container actions + 4 image actions, interactive exec/logs builders)
//! - Kubernetes (`contexts`/`namespaces`/`pods`/`delete`, JSON banner stripping, pod status/restarts/containers/shellContainers/ready/age, interactive exec/logs/describe builders)
//! - Accelerators (NVIDIA `nvidia-smi` 11-col + compute processes, Huawei Ascend `npu-smi` typed/table/CANN 24.x/multi-chip/processes)
//! - Listening ports (`ss` + `netstat` Linux/macOS/BusyBox + `lsof` TCP/Idle UDP + Windows JSON, cross-collector PID merge & `SO_REUSEPORT` support)
//! - Systemd services (system + `--user` scopes, `--plain` RHEL 7 fallback, `●` stripping, failed-first sort, 3-stage sudo fallback on `system` scope only)

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use chrono::DateTime;
use parking_lot::RwLock;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ssh::parse_distro_output;
use crate::traits::{SystemManagerService, TerminalTransport};
use crate::types::{
    DockerAction, DockerContainerInfo, DockerContainerStats, DockerImageInfo, ExecOutput,
    GpuAcceleratorInfo, KubectlPodInfo, ListeningPortInfo, ProcessInfo, SystemCapabilities,
    SystemdAction, SystemdUnitInfo, TmuxAction, TmuxSessionInfo, TransportError,
};

// ===========================================================================
// Constants & Exec Health (`execConnHealth.cjs`, `execOnSession.cjs`)
// ===========================================================================


mod commands;
mod parsers_docker;
mod parsers_gpu;
mod parsers_net_service;
mod parsers_tmux;
mod service_containers;
mod service_core;
mod service_tmux;
mod types;
mod types_extended;

pub use commands::*;
pub use parsers_docker::*;
pub use parsers_gpu::*;
pub use parsers_net_service::*;
pub use parsers_tmux::*;
pub use types::*;
pub use types_extended::*;
#[allow(unused_imports)]
use self::{commands::*, parsers_docker::*, parsers_gpu::*, parsers_net_service::*, parsers_tmux::*, types::*, types_extended::*};

#[cfg(test)]
mod tests;
