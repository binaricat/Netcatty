//! Save an edited connect queue alongside its script targets and peer queues.
//! Keep only routing metadata in the baseline, never script bodies.
use super::*;

#[derive(Default)]
pub struct QueueBaseline {
    opened: Vec<(String, Option<ScriptTrigger>, bool)>,
    hydrated: bool,
}

fn linked(script: &Snippet, host_id: &str) -> bool {
    script.targets_all_hosts == Some(true) || targets_host_explicitly(script, host_id)
}

impl QueueBaseline {
    pub fn capture(host: &Host, scripts: &[Snippet]) -> Self {
        let opened = get_editable_host_connect_script_ids(host, scripts)
            .into_iter()
            .filter_map(|id| {
                let script = script_by_id(scripts, &id)?;
                Some((id, script.trigger.clone(), linked(script, &host.id)))
            })
            .collect();
        Self {
            opened,
            hydrated: !scripts.is_empty(),
        }
    }

    pub fn sync(&self, host: &mut Host, scripts: &mut [Snippet], peers: &mut [Host]) {
        if scripts.is_empty() && !self.hydrated {
            return;
        }
        let mut retained = Vec::new();
        let mut demoted = Vec::new();
        for id in get_editable_host_connect_script_ids(host, scripts) {
            let Some(script) = scripts.iter_mut().find(|s| s.id == id && is_script(s)) else {
                continue;
            };
            let on_connect = script.trigger == Some(ScriptTrigger::OnConnect);
            let linked_now = linked(script, &host.id);
            if !on_connect || !linked_now {
                if let Some((_, trigger, was_linked)) =
                    self.opened.iter().find(|(key, _, _)| key == &id)
                {
                    // Don't undo a concurrent demotion or removal of this host.
                    if (*was_linked && !linked_now)
                        || (trigger.is_some() && trigger != &script.trigger && !on_connect)
                    {
                        demoted.push(id);
                        continue;
                    }
                }
                script.trigger = Some(ScriptTrigger::OnConnect);
                if script.targets_all_hosts != Some(true) {
                    script.targets_all_hosts = None;
                    let targets = script.targets.get_or_insert_default();
                    if !targets.contains(&host.id) {
                        targets.push(host.id.clone());
                    }
                    for peer in peers
                        .iter_mut()
                        .filter(|h| h.id != host.id && targets.contains(&h.id))
                    {
                        if let Some(ids) = peer.connect_script_ids.as_mut() {
                            if !ids.contains(&id) {
                                ids.push(id.clone());
                            }
                        }
                    }
                }
            }
            retained.push(id);
        }
        for (id, _, _) in &self.opened {
            if retained.contains(id) || demoted.contains(id) {
                continue;
            }
            if let Some(script) = scripts.iter_mut().find(|s| s.id == *id && is_script(s)) {
                if let Some(targets) = &mut script.targets {
                    targets.retain(|target| target != &host.id);
                    if targets.is_empty() {
                        script.targets = None;
                    }
                }
            }
        }
        if retained.is_empty() {
            host.connect_script_ids = None;
            host.login_script_id = None;
        } else {
            host.connect_script_ids = Some(retained);
        }
    }
}
