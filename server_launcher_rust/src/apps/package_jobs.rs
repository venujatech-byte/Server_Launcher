use std::collections::VecDeque;
use super::install::Manager;

#[derive(Clone)]
pub(super) struct PackageJob {
    pub job_id: u64,
    pub package: String,
    pub manager: Manager,
}

#[derive(Default)]
pub(super) struct PackageJobs {
    next_id: u64,
    pub queued: VecDeque<PackageJob>,
    pub active: Option<PackageJob>,
    pub completed: Vec<(PackageJob, bool, bool)>,
}

impl PackageJobs {
    pub fn contains(&self, package: &str) -> bool {
        self.active.iter().chain(&self.queued).any(|job| job.package == package)
    }

    pub fn enqueue(&mut self, package: String, manager: Manager) {
        self.next_id += 1;
        self.queued.push_back(PackageJob { job_id: self.next_id, package, manager });
    }

    pub fn finish(&mut self, job_id: u64, success: bool, cancelled: bool) -> bool {
        if self.active.as_ref().map(|job| job.job_id) != Some(job_id) {
            return false;
        }
        if let Some(job) = self.active.take() {
            self.completed.insert(0, (job, success, cancelled));
            self.completed.truncate(50);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::PackageJobs;

    #[test]
    fn duplicate_completion_cannot_finish_the_next_package() {
        let mut jobs = PackageJobs::default();
        #[cfg(windows)]
        let manager = super::Manager::Winget;
        #[cfg(target_os = "linux")]
        let manager = super::Manager::Apt;
        jobs.enqueue("first".into(), manager);
        jobs.enqueue("next".into(), manager);
        jobs.active = jobs.queued.pop_front();
        assert!(jobs.finish(1, true, false));
        assert!(jobs.contains("next"));
        jobs.active = jobs.queued.pop_front();
        assert!(!jobs.finish(1, false, true));
        assert_eq!(jobs.active.as_ref().map(|job| job.package.as_str()), Some("next"));
        assert_eq!(jobs.completed.len(), 1);
        assert!(jobs.finish(2, false, true));
    }
}
