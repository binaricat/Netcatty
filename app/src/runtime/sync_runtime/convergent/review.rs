//! A confirmation is bound to the checked data, never a persistent sync option.
use super::*;
use sha2::{Digest, Sha256};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ReplicaReview {
    pub finding: ShrinkFinding,
    pub strategy: CloudSyncStrategy,
    pub providers: Vec<String>,
    previous: Option<ShrinkFinding>,
    signature: [u8; 32],
}

impl ReplicaReview {
    pub(super) fn new(
        finding: ShrinkFinding,
        strategy: CloudSyncStrategy,
        local: &Value,
        records: &Records,
        copies: &[(String, Option<CloudCopy>)],
        providers: &Providers,
    ) -> Result<Self, DomainError> {
        let mut hash = Sha256::new();
        // The export timestamp changes between reads even without a user edit.
        let fields = local
            .as_object()
            .ok_or_else(|| blocked("Invalid local data"))?;
        let data = fields
            .iter()
            .filter(|(k, _)| k.as_str() != "syncedAt")
            .collect::<BTreeMap<_, _>>();
        let remote = copies
            .iter()
            .map(|(id, copy)| (id, copy.as_ref().map(|c| (c.version, &c.document))))
            .collect::<Vec<_>>();
        let targets = providers
            .iter()
            .map(|p| p.webdav_review_id())
            .collect::<Vec<_>>();
        serde_json::to_writer(&mut hash, &(data, records, remote, targets)).map_err(storage)?;
        Ok(Self {
            finding,
            strategy,
            providers: copies.iter().map(|(id, _)| id.clone()).collect(),
            previous: None,
            signature: hash.finalize().into(),
        })
    }
}

impl SyncRuntime {
    pub(super) fn check_review(
        &mut self,
        review: ReplicaReview,
        chat: Option<ShrinkFinding>,
        approval: Option<&ReplicaReview>,
    ) -> Result<(), DomainError> {
        // Never let confirming vault deletions silently authorize chat deletions.
        let mut current = review;
        if let Some(confirmed) = approval.filter(|r| self.replica_review.as_ref() == Some(*r)) {
            if let Some(chat) = chat {
                let mut second = current.clone();
                second.previous = Some(std::mem::replace(&mut second.finding, chat));
                if confirmed == &second {
                    return Ok(());
                }
                if confirmed == &current {
                    current = second;
                }
            } else if confirmed == &current {
                return Ok(());
            }
        }
        let chats = current.finding.entity_type
            == Some(netcatty_domain::models::CloudSyncPayloadEntityKey::AiSessions);
        self.replica_review = Some(current);
        Err(blocked(if chats {
            "Sync would remove too many chat sessions"
        } else {
            "Sync would remove too many saved items"
        }))
    }
}
