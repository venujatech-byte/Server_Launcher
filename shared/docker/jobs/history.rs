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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history_key: Option<u64>,
    target: JobTarget,
    operation: String,
    label: String,
    state: JobState,
    queued_at: SystemTime,
    started_at: Option<SystemTime>,
    finished_at: Option<SystemTime>,
    output: String,
}

impl Entry {
    fn capture(job: &Job) -> Self {
        let snapshot = job.snapshot();
        let build = job.build_output();
        let output = match build.as_deref().filter(|text| !text.trim().is_empty()) {
            Some(text)
                if snapshot.output.trim().is_empty() || text.trim() == snapshot.output.trim() =>
            {
                text.to_owned()
            }
            Some(text) => format!("{text}\n{}", snapshot.output),
            None => snapshot.output.to_string(),
        };
        let mut output = redact(output.as_bytes(), &[]);
        output.truncate(output.floor_char_boundary(OUTPUT_LIMIT));
        Self {
            id: snapshot.id,
            history_key: job.history_key,
            target: snapshot.target,
            operation: snapshot.operation,
            label: snapshot.details.label,
            state: snapshot.state,
            queued_at: snapshot.queued_at,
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
        Job {
            wake: None,
            history_key: self.history_key,
            revision: Arc::clone(revision),
            data: Arc::new(Mutex::new(JobSnapshot {
                target: self.target,
                operation: self.operation,
                id: self.id,
                details: JobDetails::new(self.label, Probe::Engine),
                state,
                queued_at: self.queued_at,
                started_at: self.started_at,
                finished_at: self.finished_at,
                output: output.into(),
            })),
            cancel: Arc::default(),
            live: Arc::default(),
            build: None,
            queue: Weak::new(),
            history: Weak::new(),
        }
    }
}

// Runtime IDs can overlap across launcher instances. These fields stay fixed
// through state changes and when a conflicting ID is reassigned on disk.
#[derive(Eq, Hash, PartialEq)]
struct JobKey {
    history_key: Option<u64>,
    queued_at: SystemTime,
    target: JobTarget,
    operation: String,
    label: String,
}

impl Entry {
    fn key(&self) -> JobKey {
        JobKey {
            history_key: self.history_key,
            queued_at: self.queued_at,
            target: self.target.clone(),
            operation: self.operation.clone(),
            label: self.label.clone(),
        }
    }
}

#[derive(Default)]
struct PendingUpdates {
    changes: HashMap<JobKey, Option<Entry>>,
    error: Option<String>,
}

pub(super) struct History {
    path: PathBuf,
    pending: Mutex<PendingUpdates>,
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
            },
            records,
        ))
    }

    pub(super) fn record(&self, job: &Job) {
        let mut pending = self.pending.lock().unwrap();
        let entry = Entry::capture(job);
        pending.changes.insert(entry.key(), Some(entry));
        self.save(&mut pending);
    }

    pub(super) fn remove(&self, jobs: &[Job]) {
        let mut pending = self.pending.lock().unwrap();
        for job in jobs {
            pending.changes.insert(Entry::capture(job).key(), None);
        }
        self.save(&mut pending);
    }

    pub(super) fn flush(&self) {
        self.save(&mut self.pending.lock().unwrap());
    }

    pub(super) fn error(&self) -> Option<String> {
        self.pending.lock().unwrap().error.clone()
    }

    fn save(&self, pending: &mut PendingUpdates) {
        if pending.changes.is_empty() {
            return;
        }
        match self.merge_and_save(&pending.changes) {
            Ok(()) => {
                pending.changes.clear();
                pending.error = None;
            }
            Err(error) => {
                pending.error = Some(if error.kind() == io::ErrorKind::WouldBlock {
                    "Waiting to save Docker job history. Another launcher is holding the history lock.".into()
                } else {
                    format!("Could not save Docker job history: {error}")
                });
            }
        }
    }

    fn merge_and_save(&self, changes: &HashMap<JobKey, Option<Entry>>) -> io::Result<()> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::from)?;

        let mut entries = read(&self.path)?;
        for (key, change) in changes {
            let existing = entries.iter().position(|entry| entry.key() == *key);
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
        entries.sort_by_key(|entry| (entry.queued_at, entry.id));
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
