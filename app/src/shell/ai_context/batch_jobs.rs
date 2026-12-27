//! A bulk id only indexes real visible terminal jobs for this shell.
//! The per-chat executor rechecks ownership, generation and policy.
use super::*;
use netcatty_transport::ai::{JobAction, JobExecutorFn, JobPermission};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Batches(parking_lot::Mutex<VecDeque<(String, Vec<(String, String)>)>>);

async fn invoke(exec: &JobExecutorFn, action: JobAction, args: Value) -> Result<Value, String> {
    let result = exec(action, args).await?;
    serde_json::from_str(&result).map_err(|e| e.to_string())
}

impl Batches {
    pub(super) async fn execute(
        &self,
        exec: &JobExecutorFn,
        tool: &str,
        args: &Value,
        permission: JobPermission,
    ) -> Result<Value, String> {
        if tool == "terminal_start_bulk" {
            let req = bulk::parse_bulk_request(args, "terminal_start")?;
            let input = |sid: &String| json!({"sessionId":sid,"command":req.command});
            for id in &req.session_ids {
                invoke(exec, JobAction::Review, input(id)).await?;
            }
            let mut jobs = Vec::new();
            let mut entries = Vec::new();
            for sid in &req.session_ids {
                let start = invoke(exec, JobAction::Start(permission), input(sid)).await;
                match start {
                    Ok(job) => {
                        if let Some(id) = job["jobId"].as_str() {
                            entries.push((sid.clone(), id.to_owned()));
                        }
                        jobs.push(job);
                    }
                    Err(error) => jobs.push(json!({"sessionId":sid,"ok":false,"error":error})),
                }
            }
            let bulk_id = format!("bulk_{}", uuid::Uuid::new_v4().simple());
            let complete = entries.len() == req.session_ids.len();
            let mut records = self.0.lock();
            if !entries.is_empty() {
                if records.len() >= 256 {
                    records.pop_front();
                }
                records.push_back((bulk_id.clone(), entries));
            }
            return Ok(json!({"bulkId":bulk_id,"ok":complete,"jobs":jobs}));
        }
        let id = args["bulkId"].as_str().ok_or("bulkId is required")?;
        let entries = self
            .0
            .lock()
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, jobs)| jobs.clone())
            .ok_or("Unknown bulk job")?;
        let stop = tool == "terminal_stop_bulk";
        let mut jobs = Vec::new();
        let mut stopped = 0;
        for (sid, job_id) in entries {
            let action = if stop {
                JobAction::Stop
            } else {
                JobAction::Poll
            };
            match invoke(exec, action, json!({"jobId":job_id})).await {
                Ok(mut job) => {
                    if stop && job["ok"] != false {
                        stopped += 1;
                    }
                    if let Some(map) = job.as_object_mut() {
                        map.insert("sessionId".into(), sid.into());
                    }
                    jobs.push(job);
                }
                Err(error) => {
                    jobs.push(json!({"sessionId":sid,"jobId":job_id,"ok":false,"error":error}))
                }
            }
        }
        let mut result = json!({"bulkId":id,"jobs":jobs});
        if stop {
            result["stopped"] = stopped.into();
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "batch_jobs_tests.rs"]
mod tests;
