use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jobs_core::{
    BackgroundJobRunner, JobContext, JobError, JobEvent, JobId, JobJoinHandle, JobSnapshot, JobSpec,
};

#[derive(Clone, Default)]
pub struct JobManager {
    runner: BackgroundJobRunner,
    active: Arc<Mutex<BTreeMap<JobId, JobJoinHandle>>>,
}

impl JobManager {
    pub fn spawn<F>(&self, spec: JobSpec, run: F) -> jobs_core::Result<JobSnapshot>
    where
        F: FnOnce(JobContext) -> jobs_core::Result<()> + Send + 'static,
    {
        // Held while spawning, so the job is never running without being listed as active.
        let mut active = self.active_jobs()?;
        let handle = self.runner.spawn(spec, run)?;
        let id = handle.id().clone();
        active.insert(id.clone(), handle);
        self.snapshot(&id)?
            .ok_or_else(|| JobError::StateUnavailable(format!("job `{id}` was not tracked")))
    }

    pub fn snapshots(&self) -> jobs_core::Result<Vec<JobSnapshot>> {
        self.runner.tracker().snapshots()
    }

    pub fn snapshot(&self, id: &JobId) -> jobs_core::Result<Option<JobSnapshot>> {
        self.runner.tracker().snapshot(id)
    }

    pub fn events(&self, id: &JobId) -> jobs_core::Result<Vec<JobEvent>> {
        self.runner.tracker().events(id)
    }

    pub fn has_active_kind_prefix(&self, prefix: &str) -> jobs_core::Result<bool> {
        let mut active = self.active_jobs()?;
        Ok(!self.running_kind_prefix(&mut active, prefix)?.is_empty())
    }

    pub fn request_cancel(&self, id: &JobId) -> jobs_core::Result<()> {
        if let Some(handle) = self.active_jobs()?.get(id) {
            return handle.request_cancel();
        }
        // Cancelling a finished job stays a no-op after its handle is gone.
        match self.snapshot(id)? {
            Some(_) => Ok(()),
            None => Err(JobError::InvalidArgument(format!(
                "unknown active job `{id}`"
            ))),
        }
    }

    pub fn request_cancel_kind_prefix(&self, prefix: &str) -> jobs_core::Result<Vec<JobId>> {
        let mut active = self.active_jobs()?;
        let ids = self.running_kind_prefix(&mut active, prefix)?;
        for id in &ids {
            if let Some(handle) = active.get(id) {
                handle.request_cancel()?;
            }
        }
        Ok(ids)
    }

    /// Lists unfinished jobs of a kind and drops the handles of finished ones, which would
    /// otherwise keep their ended threads allocated. Reads only the active jobs, not the
    /// logs of every job since startup.
    fn running_kind_prefix(
        &self,
        active: &mut BTreeMap<JobId, JobJoinHandle>,
        prefix: &str,
    ) -> jobs_core::Result<Vec<JobId>> {
        let mut running = Vec::new();
        let mut finished = Vec::new();
        for id in active.keys() {
            match self.snapshot(id)? {
                Some(snapshot) if !snapshot.status.is_terminal() => {
                    let kind = snapshot.spec.kind.as_deref();
                    if kind.is_some_and(|kind| kind.starts_with(prefix)) {
                        running.push(id.clone());
                    }
                }
                _ => finished.push(id.clone()),
            }
        }
        for id in finished {
            active.remove(&id);
        }
        Ok(running)
    }

    pub fn wait_for_terminal(&self, ids: &[JobId], timeout: Duration) -> jobs_core::Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            let mut running = Vec::new();
            for id in ids {
                if let Some(snapshot) = self.snapshot(id)? {
                    if !snapshot.status.is_terminal() {
                        running.push(id.to_string());
                    }
                }
            }
            if running.is_empty() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(JobError::Failed(format!(
                    "timed out waiting for job(s) to stop: {}",
                    running.join(", ")
                )));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn active_jobs(
        &self,
    ) -> jobs_core::Result<std::sync::MutexGuard<'_, BTreeMap<JobId, JobJoinHandle>>> {
        self.active
            .lock()
            .map_err(|_| JobError::StateUnavailable("active job registry lock poisoned".into()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    use jobs_core::{JobSpec, JobStatus};
    use uuid::Uuid;

    use super::JobManager;

    #[test]
    fn finished_jobs_release_their_worker_handles() {
        let jobs = JobManager::default();
        for index in 0..5 {
            let spec = JobSpec::new(format!("index.watch.{index}"), "Short job")
                .and_then(|spec| spec.with_kind("index.watch"))
                .unwrap();
            let id = jobs.spawn(spec, |_| Ok(())).unwrap().spec.id;
            jobs.wait_for_terminal(std::slice::from_ref(&id), Duration::from_secs(2))
                .unwrap();
            jobs.request_cancel(&id).unwrap();
        }

        assert!(!jobs.has_active_kind_prefix("index.").unwrap());
        assert_eq!(jobs.active.lock().unwrap().len(), 0);
        assert_eq!(jobs.snapshots().unwrap().len(), 5);
    }

    #[test]
    fn cancels_and_waits_for_jobs_by_kind_prefix() {
        let jobs = JobManager::default();
        let spec = JobSpec::new(
            format!("index.manual.{}", Uuid::new_v4()),
            "Cancellable index job",
        )
        .and_then(|spec| spec.with_kind("index.manual"))
        .unwrap();
        let started = Arc::new(Barrier::new(2));
        let worker_started = Arc::clone(&started);
        let snapshot = jobs
            .spawn(spec, move |context| {
                worker_started.wait();
                loop {
                    context.check_cancelled()?;
                    std::thread::sleep(Duration::from_millis(5));
                }
            })
            .unwrap();

        started.wait();
        let cancelled = jobs.request_cancel_kind_prefix("index.").unwrap();
        assert_eq!(cancelled, vec![snapshot.spec.id.clone()]);
        jobs.wait_for_terminal(&cancelled, Duration::from_secs(2))
            .unwrap();

        let snapshot = jobs.snapshot(&snapshot.spec.id).unwrap().unwrap();
        assert_eq!(snapshot.status, JobStatus::Cancelled);
    }
}
