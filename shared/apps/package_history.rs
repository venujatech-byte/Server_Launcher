//! Pure persistence projection for completed package downloads, not installs.

use super::{
    install::{valid_package, Manager},
    package_jobs::PackageJobs,
};
use crate::config::PackageDownload;
use std::collections::{BTreeMap, HashMap};

type History = BTreeMap<String, Vec<PackageDownload>>;

pub(crate) fn restore_endpoints<T>(
    mut history: History,
    mut restore: impl FnMut(Vec<PackageDownload>) -> T,
) -> (T, HashMap<String, T>) {
    let local = restore(history.remove("local").unwrap_or_default());
    let remote = history
        .into_iter()
        .map(|(endpoint, rows)| (endpoint, restore(rows)))
        .collect();
    (local, remote)
}

pub(crate) fn save_endpoints<T>(
    local: &T,
    remote: &HashMap<String, T>,
    mut serialize: impl FnMut(&T) -> Vec<PackageDownload>,
) -> History {
    let local = serialize(local);
    remote
        .iter()
        .map(|(endpoint, state)| (endpoint.clone(), serialize(state)))
        .chain(std::iter::once(("local".into(), local)))
        .filter(|(_, rows)| !rows.is_empty())
        .collect()
}

pub(super) fn restore(jobs: &mut PackageJobs, rows: Vec<PackageDownload>) {
    // The existing cap applies before validity filtering, per endpoint.
    for row in rows.into_iter().take(50) {
        if let Some(manager) =
            Manager::from_stored_name(&row.manager).filter(|_| valid_package(&row.package))
        {
            jobs.restore_install(row.package, manager);
        }
    }
}

pub(super) fn serialize(jobs: &PackageJobs) -> Vec<PackageDownload> {
    jobs.completed
        .iter()
        .filter(|(job, success, _)| *success && !job.remove)
        .map(|(job, _, _)| PackageDownload {
            package: job.package.clone(),
            manager: job.manager.stored_name().into(),
        })
        .collect()
}

fn restore_completed(rows: Vec<PackageDownload>) -> PackageJobs {
    let mut jobs = PackageJobs::default();
    restore(&mut jobs, rows);
    jobs
}

/// The same endpoint loader and serializer used by the actual apps, but with
/// completed job records only. Does not create an installer or probe managers.
pub(crate) fn round_trip(history: History) -> History {
    let (local, remote) = restore_endpoints(history, restore_completed);
    save_endpoints(&local, &remote, serialize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_restores_completed_records_only_and_caps_before_filtering() {
        let rows = (0..51)
            .map(|i| PackageDownload {
                package: format!("package{i}"),
                manager: if i == 0 { "unknown" } else { "apt" }.into(),
            })
            .collect();
        let (local, remote) = restore_endpoints(
            BTreeMap::from([
                ("local".into(), rows),
                (
                    "remote-fixture".into(),
                    vec![PackageDownload {
                        package: "remote-package".into(),
                        manager: "dnf5".into(),
                    }],
                ),
            ]),
            restore_completed,
        );
        for jobs in std::iter::once(&local).chain(remote.values()) {
            assert!(jobs.active.is_none() && jobs.queued.is_empty());
            assert!(jobs
                .completed
                .iter()
                .all(|(job, ok, cancelled)| *ok && !cancelled && !job.remove));
        }
        let encoded = save_endpoints(&local, &remote, serialize);
        assert_eq!(encoded["local"].len(), 49);
        assert_eq!(encoded["local"][0].package, "package1");
        assert_eq!(encoded["local"][48].package, "package49");
        assert_eq!(encoded["remote-fixture"][0].manager, "dnf5");
    }
}
