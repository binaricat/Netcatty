//! Profile-wide SFTP admission (globalTransferScheduler.ts). A particular
//! owner and endpoint pair has the same eligibility for all of its jobs.
//! Only the head of each such queue participates in a scheduling decision.
use super::*;
use std::cmp::Reverse;
use std::collections::BTreeSet;
use tokio::sync::Notify;

type SharedSlots = parking_lot::Mutex<TransferSlots>;
static PROFILES: std::sync::LazyLock<parking_lot::Mutex<HashMap<PathBuf, Weak<SharedSlots>>>> =
    std::sync::LazyLock::new(Default::default);

struct ProfileGuard(PathBuf);
impl Drop for ProfileGuard {
    fn drop(&mut self) {
        let mut profiles = PROFILES.lock();
        // A new window may have registered a fresh scheduler in the meantime.
        if profiles
            .get(&self.0)
            .is_some_and(|state| state.strong_count() == 0)
        {
            profiles.remove(&self.0);
        }
    }
}

type Rank = (Reverse<u64>, u64, u64); // explicit priority, enqueue order, ticket

#[derive(Clone, Hash, PartialEq, Eq)]
struct Lane {
    owner: u64,
    resources: Vec<String>,
}

fn resources(source: &str, target: &str) -> Vec<String> {
    let mut keys = [source, target]
        .into_iter()
        .filter(|&key| key != LOCAL_FS_KEY)
        .map(|key| {
            transfer_host_id(key)
                .map(|host| format!("host:{host}"))
                .unwrap_or_else(|| format!("session:{key}"))
        })
        .collect::<Vec<_>>();
    keys.sort();
    keys.dedup();
    if keys.is_empty() {
        keys.push("local".into());
    }
    keys
}

pub(super) struct TransferConcurrencyGate {
    state: Arc<SharedSlots>,
    owner: u64,
}

#[derive(PartialEq, Eq)]
enum Phase {
    Waiting,
    Granted,
    Taken,
    Parked,
}

struct Job {
    lane: Lane,
    name: String,
    rank: Rank,
    phase: Phase,
    wake: Arc<Notify>,
}

#[derive(Default)]
struct TransferSlots {
    profile: Option<ProfileGuard>,
    admission_holds: usize,
    limit: usize,
    active: HashMap<String, usize>,
    queues: HashMap<Lane, BTreeSet<Rank>>,
    jobs: HashMap<u64, Job>,
    last_owner: Option<u64>,
    sequence: u64,
    #[cfg(test)]
    held: usize,
    #[cfg(test)]
    examined: usize,
}

impl TransferSlots {
    fn next(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }

    fn available(&self, lane: &Lane) -> bool {
        #[cfg(test)]
        let limit = self.limit.saturating_sub(self.held);
        #[cfg(not(test))]
        let limit = self.limit;
        #[cfg(test)]
        if lane.resources.is_empty() {
            return limit > 0 && self.active.values().all(|&count| count < limit);
        }
        lane.resources
            .iter()
            .all(|key| self.active.get(key).copied().unwrap_or(0) < limit)
    }

    fn release(&mut self, lane: &Lane) {
        #[cfg(test)]
        if lane.resources.is_empty() {
            self.held -= 1;
        }
        for key in &lane.resources {
            let count = self.active.get_mut(key).expect("granted resource");
            *count -= 1;
            if *count == 0 {
                self.active.remove(key);
            }
        }
    }

    fn remove_waiting(&mut self, lane: &Lane, rank: Rank) {
        let queue = self.queues.get_mut(lane).expect("queued lane");
        queue.remove(&rank);
        if queue.is_empty() {
            self.queues.remove(lane);
        }
    }

    fn pump(&mut self) {
        while self.admission_holds == 0 {
            #[cfg(test)]
            {
                self.examined += self.queues.len();
            }
            let Some((lane, rank)) = self
                .queues
                .iter()
                .filter(|(lane, _)| self.available(lane))
                .map(|(lane, queue)| (lane, *queue.first().expect("nonempty lane")))
                .min_by_key(|(lane, rank)| (rank.0, self.last_owner == Some(lane.owner), rank.1))
            else {
                return;
            };
            let lane = lane.clone();
            self.remove_waiting(&lane, rank);
            self.last_owner = Some(lane.owner);
            #[cfg(test)]
            if lane.resources.is_empty() {
                self.held += 1;
            }
            for key in lane.resources {
                *self.active.entry(key).or_default() += 1;
            }
            let job = self.jobs.get_mut(&rank.2).expect("queued ticket");
            job.phase = Phase::Granted;
            job.wake.notify_one();
        }
    }

    fn withdraw(&mut self, ticket: u64) -> Job {
        let job = self.jobs.remove(&ticket).expect("live ticket");
        match job.phase {
            Phase::Waiting => self.remove_waiting(&job.lane, job.rank),
            Phase::Granted => self.release(&job.lane),
            // The slot guard now owns a taken grant.
            Phase::Taken | Phase::Parked => {}
        }
        job
    }
}

// No writer may start in the middle of dispatching Cancel All.
struct AdmissionHold(Arc<TransferConcurrencyGate>);
impl Drop for AdmissionHold {
    fn drop(&mut self) {
        let mut state = self.0.state.lock();
        state.admission_holds -= 1;
        state.pump();
    }
}

impl LiveSftpController {
    pub(crate) fn hold_transfer_admission(&self) -> impl Drop + 'static {
        let gate = self.concurrency_gate.clone();
        let mut state = gate.state.lock();
        if state.admission_holds == 0 {
            // A notification is only a reservation. Requeue every grant that
            // the worker has not yet taken, under the same lock as take().
            let reserved: Vec<_> = state
                .jobs
                .iter()
                .filter_map(|(&id, job)| (job.phase == Phase::Granted).then_some(id))
                .collect();
            for id in reserved {
                let mut job = state.withdraw(id);
                job.phase = Phase::Waiting;
                state
                    .queues
                    .entry(job.lane.clone())
                    .or_default()
                    .insert(job.rank);
                state.jobs.insert(id, job);
            }
        }
        state.admission_holds += 1;
        drop(state);
        AdmissionHold(gate)
    }
}

pub(super) struct TransferSlotGuard {
    gate: Arc<TransferConcurrencyGate>,
    lane: Lane,
}

impl Drop for TransferSlotGuard {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock();
        state.release(&self.lane);
        state.pump();
    }
}

// Ticket identity is independent of task ID. Dropping an aborted attempt
// must never delete a retry or an identically named task in another window.
pub(super) struct PendingTransferSlot {
    gate: Arc<TransferConcurrencyGate>,
    ticket: u64,
    wake: Arc<Notify>,
}

impl Drop for PendingTransferSlot {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock();
        if state.withdraw(self.ticket).phase == Phase::Granted {
            state.pump();
        }
    }
}

impl PendingTransferSlot {
    pub(super) fn park(&mut self) {
        let mut state = self.gate.state.lock();
        let mut job = state.withdraw(self.ticket);
        job.phase = Phase::Parked;
        state.jobs.insert(self.ticket, job);
        state.pump();
    }

    pub(super) fn resume(&self) {
        let mut state = self.gate.state.lock();
        let order = state.next();
        let job = state.jobs.get_mut(&self.ticket).unwrap();
        if job.phase != Phase::Parked {
            return;
        }
        job.phase = Phase::Waiting;
        job.rank.1 = order;
        let (lane, rank) = (job.lane.clone(), job.rank);
        state.queues.entry(lane).or_default().insert(rank);
        state.pump();
    }

    pub(super) async fn acquire(
        mut self,
        cancel: &CancellationToken,
    ) -> Result<TransferSlotGuard, TransportError> {
        self.wait_for_slot(cancel).await
    }

    pub(super) async fn wait_for_slot(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<TransferSlotGuard, TransportError> {
        // Yield periodically on bursts of immediately completed tiny files.
        if self.ticket % 64 == 0 {
            tokio::task::yield_now().await;
        }
        loop {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            {
                let mut state = self.gate.state.lock();
                let job = state.jobs.get_mut(&self.ticket).unwrap();
                if job.phase == Phase::Granted {
                    job.phase = Phase::Taken;
                    return Ok(TransferSlotGuard {
                        gate: self.gate.clone(),
                        lane: job.lane.clone(),
                    });
                }
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = self.wake.notified() => {}
            }
        }
    }
}

impl TransferConcurrencyGate {
    fn validated_limit(limit: usize) -> usize {
        if (1..=16).contains(&limit) {
            limit
        } else {
            usize::from(netcatty_domain::models::AppSettings::DEFAULT_FOLDER_TRANSFER_CONCURRENCY)
        }
    }

    pub(super) fn new(limit: usize) -> Self {
        Self {
            state: Arc::new(parking_lot::Mutex::new(TransferSlots {
                limit: Self::validated_limit(limit),
                ..Default::default()
            })),
            owner: 0,
        }
    }

    pub(super) fn for_profile(root: &Path, limit: usize) -> Self {
        let key = root.canonicalize().unwrap_or_else(|_| root.to_owned());
        let mut profiles = PROFILES.lock();
        if let Some(state) = profiles.get(&key).and_then(Weak::upgrade) {
            let owner = state.lock().next();
            Self { state, owner }
        } else {
            let gate = Self::new(limit);
            gate.state.lock().profile = Some(ProfileGuard(key.clone()));
            profiles.insert(key, Arc::downgrade(&gate.state));
            gate
        }
    }

    pub(super) fn limit(&self) -> usize {
        self.state.lock().limit
    }

    pub(super) fn set_limit(&self, limit: usize) {
        let mut state = self.state.lock();
        state.limit = Self::validated_limit(limit);
        state.pump();
    }

    pub(super) fn enqueue_transfer(
        self: &Arc<Self>,
        id: &str,
        source: &str,
        target: &str,
    ) -> PendingTransferSlot {
        self.schedule(id, resources(source, target))
    }

    fn schedule(self: &Arc<Self>, id: &str, resources: Vec<String>) -> PendingTransferSlot {
        let mut state = self.state.lock();
        let ticket = state.next();
        let rank = (Reverse(0), ticket, ticket);
        let lane = Lane {
            owner: self.owner,
            resources,
        };
        let wake = Arc::new(Notify::new());
        state.queues.entry(lane.clone()).or_default().insert(rank);
        state.jobs.insert(
            ticket,
            Job {
                lane,
                name: id.to_owned(),
                rank,
                phase: Phase::Waiting,
                wake: wake.clone(),
            },
        );
        state.pump();
        PendingTransferSlot {
            gate: self.clone(),
            ticket,
            wake,
        }
    }

    pub(super) fn prioritize(&self, id: &str) -> bool {
        let mut state = self.state.lock();
        let Some((&ticket, _)) = state.jobs.iter().find(|(_, job)| {
            job.lane.owner == self.owner
                && job.name == id
                && matches!(job.phase, Phase::Waiting | Phase::Parked)
        }) else {
            return false;
        };
        let mut job = state.withdraw(ticket);
        job.rank.0 = Reverse(state.next());
        if job.phase == Phase::Waiting {
            state
                .queues
                .entry(job.lane.clone())
                .or_default()
                .insert(job.rank);
        }
        state.jobs.insert(ticket, job);
        state.pump();
        true
    }

    // Tests can hold an arbitrary amount of capacity before the fixture's
    // remote endpoints have been registered. Production jobs always have keys.
    #[cfg(test)]
    pub(super) fn enqueue(self: &Arc<Self>, id: &str) -> PendingTransferSlot {
        self.schedule(id, Vec::new())
    }

    #[cfg(test)]
    pub(super) async fn acquire(
        self: &Arc<Self>,
        cancel: &CancellationToken,
    ) -> Result<TransferSlotGuard, TransportError> {
        self.enqueue("test").acquire(cancel).await
    }
}

#[cfg(test)]
mod tests;
