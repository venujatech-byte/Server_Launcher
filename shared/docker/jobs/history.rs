//! Persist bounded Docker job snapshots beside the launcher configuration.

use super::*;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

pub(super) const LIMIT: usize = 128;

#[derive(Clone, Deserialize, Serialize)]
struct Entry {
    id: u64,
    #[serde(flatten)]
    key: JobKey,
    state: JobState,
    started_at: Option<SystemTime>,
    finished_at: Option<SystemTime>,
    output: String,
}

impl Entry {
    fn capture(job: &Job) -> Self {
        let snapshot = job.shared_snapshot();
        let text = output::combined_output(job.build_output().as_ref(), &snapshot.output);
        let output = redact(text.as_bytes(), &[]);
        Self {
            id: snapshot.id,
            key: JobKey::from_snapshot(job, &snapshot),
            state: snapshot.state,
            started_at: snapshot.started_at,
            finished_at: snapshot.finished_at,
            output,
        }
    }

    fn restore(self, revision: &Arc<AtomicU64>) -> Job {
        let (state, output) = match self.state {
            JobState::Queued | JobState::Running => {
                let message =
                    "This job was active in another launcher session. Check the engine for its outcome.";
                let output = if self.output.trim().is_empty() {
                    message.to_owned()
                } else {
                    format!("{message}\n\n{}", self.output)
                };
                (JobState::Unknown, output)
            }
            state => (state, self.output),
        };
        Job::from_snapshot(JobSnapshot {
            target: self.key.target,
            operation: self.key.operation,
            id: self.id,
            details: JobDetails::new(self.key.label, Probe::Engine),
            state,
            queued_at: self.key.queued_at,
            started_at: self.started_at,
            finished_at: self.finished_at,
            output: output.into(),
        }, Arc::clone(revision), self.key.history_key)
    }
}

// Runtime IDs can overlap across launcher instances. These fields stay fixed
// through state changes and when a conflicting ID is reassigned on disk.
#[derive(Clone, Deserialize, Serialize, Eq, Hash, PartialEq)]
struct JobKey {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history_key: Option<u64>,
    queued_at: SystemTime,
    target: JobTarget,
    operation: String,
    label: String,
}

impl JobKey {
    fn from_snapshot(job: &Job, snapshot: &JobSnapshot) -> Self {
        Self {
            history_key: job.history_key,
            queued_at: snapshot.queued_at,
            target: snapshot.target.clone(),
            operation: snapshot.operation.clone(),
            label: snapshot.details.label.clone(),
        }
    }
}

type Changes = HashMap<JobKey, Option<Entry>>;

pub(super) struct History {
    path: PathBuf,
    pending: Mutex<Changes>,
    // Repaints must not wait for the writer to sync the history file.
    error: Mutex<Option<String>>,
}

impl History {
    pub(super) fn open(
        path: &Path,
        revision: &Arc<AtomicU64>,
    ) -> io::Result<(Self, VecDeque<Job>)> {
        fs::create_dir_all(parent(path))?;
        // Writers replace the JSON atomically. Opening it never needs the lock.
        let entries = read(path)?;
        let keep_from = entries.len().saturating_sub(LIMIT);
        let records = entries
            .into_iter()
            .skip(keep_from)
            .map(|entry| entry.restore(revision))
            .collect();
        Ok((
            Self {
                path: path.to_owned(),
                pending: Mutex::default(),
                error: Mutex::default(),
            },
            records,
        ))
    }

    pub(super) fn record(&self, job: &Job) {
        let mut pending = self.pending.lock().unwrap();
        // A job can become clearable before its worker reaches this final save.
        if job.live.lock().unwrap().history_removed {
            return;
        }
        let entry = Entry::capture(job);
        pending.insert(entry.key.clone(), Some(entry));
        self.save(&mut pending);
    }

    pub(super) fn remove(&self, jobs: &[Job]) {
        let mut pending = self.pending.lock().unwrap();
        for job in jobs {
            job.live.lock().unwrap().history_removed = true;
            let key = JobKey::from_snapshot(job, &job.shared_snapshot());
            pending.insert(key, None);
        }
        self.save(&mut pending);
    }

    pub(super) fn flush(&self) {
        if let Ok(mut pending) = self.pending.try_lock() {
            self.save(&mut pending);
        }
    }

    pub(super) fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    fn save(&self, pending: &mut Changes) {
        if pending.is_empty() {
            return;
        }
        let error = match self.merge_and_save(pending) {
            Ok(()) => {
                pending.clear();
                None
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock =>
                Some("Waiting to save Docker job history. Another launcher is holding the history lock.".into()),
            Err(error) => Some(format!("Could not save Docker job history: {error}")),
        };
        *self.error.lock().unwrap() = error;
    }

    fn merge_and_save(&self, changes: &Changes) -> io::Result<()> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::from)?;

        let mut entries = read(&self.path)?;
        for (key, change) in changes {
            let existing = entries.iter().position(|entry| entry.key == *key);
            match (existing, change) {
                (Some(index), Some(update)) => {
                    let id = entries[index].id;
                    entries[index] = Entry {
                        id,
                        ..update.clone()
                    };
                }
                (Some(index), None) => {
                    entries.remove(index);
                }
                (None, Some(update)) => {
                    let id = if entries.iter().any(|entry| entry.id == update.id) {
                        entries
                            .iter()
                            .map(|entry| entry.id)
                            .max()
                            .unwrap_or_default()
                            .checked_add(1)
                            .ok_or_else(|| io::Error::other("Docker job ID limit reached"))?
                    } else {
                        update.id
                    };
                    entries.push(Entry {
                        id,
                        ..update.clone()
                    });
                }
                (None, None) => {}
            }
        }
        entries.sort_by_key(|entry| (entry.key.queued_at, entry.id));
        let keep_from = entries.len().saturating_sub(LIMIT);
        let mut temp = tempfile::NamedTempFile::new_in(parent(&self.path))?;
        let mut output = BufWriter::new(temp.as_file_mut());
        serde_json::to_writer_pretty(&mut output, &entries[keep_from..])?;
        output.write_all(b"\n")?;
        output.flush()?;
        drop(output);
        temp.as_file().sync_all()?;
        temp.persist(&self.path)?;
        Ok(())
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn read(path: &Path) -> io::Result<Vec<Entry>> {
    match File::open(path) {
        Ok(file) => Ok(serde_json::from_reader(io::BufReader::new(file))?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

#[test]
fn status_and_retry_do_not_wait_for_an_active_writer() {
    let directory = tempfile::tempdir().unwrap();
    let (store, _) = History::open(&directory.path().join("jobs.json"), &Arc::default()).unwrap();
    *store.error.lock().unwrap() = Some("retry later".into());
    let _writer = store.pending.lock().unwrap();
    store.flush();
    assert_eq!(store.error().as_deref(), Some("retry later"));
}
