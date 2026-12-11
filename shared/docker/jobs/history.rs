//! Persist bounded Docker job snapshots beside the launcher configuration.

use super::*;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

pub(super) const LIMIT: usize = 128;

#[derive(Deserialize, Serialize)]
struct Entry {
    id: u64,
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
            JobState::Queued => (
                JobState::Canceled,
                "Launcher closed before the job started.".into(),
            ),
            JobState::Running => {
                let message =
                    "Launcher closed while this job was running. The engine outcome is unknown.";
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

pub(super) struct History {
    path: PathBuf,
    // Keep the separate lock file open while this instance can replace the JSON file.
    _lock: File,
    records: Mutex<Vec<Job>>,
    error: Mutex<Option<String>>,
}

impl History {
    pub(super) fn open(
        path: &Path,
        revision: &Arc<AtomicU64>,
    ) -> io::Result<(Self, VecDeque<Job>)> {
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::from)?;

        let mut records = VecDeque::new();
        match File::open(path) {
            Ok(file) => {
                let entries: Vec<Entry> = serde_json::from_reader(io::BufReader::new(file))?;
                let keep_from = entries.len().saturating_sub(LIMIT);
                records.extend(
                    entries
                        .into_iter()
                        .skip(keep_from)
                        .map(|entry| entry.restore(revision)),
                );
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let history = Self {
            path: path.to_owned(),
            _lock: lock,
            records: Mutex::new(records.iter().cloned().collect()),
            error: Mutex::default(),
        };
        Ok((history, records))
    }

    pub(super) fn update(&self, records: &VecDeque<Job>) {
        let mut tracked = self.records.lock().unwrap();
        tracked.clear();
        tracked.extend(
            records
                .iter()
                .skip(records.len().saturating_sub(LIMIT))
                .cloned(),
        );
        self.save(&tracked);
    }

    pub(super) fn flush(&self) {
        self.save(&self.records.lock().unwrap());
    }

    pub(super) fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    fn save(&self, records: &[Job]) {
        let result = (|| -> io::Result<()> {
            let parent = self
                .path
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            let entries = records.iter().map(Entry::capture).collect::<Vec<_>>();
            let mut output = BufWriter::new(temp.as_file_mut());
            serde_json::to_writer_pretty(&mut output, &entries)?;
            output.write_all(b"\n")?;
            output.flush()?;
            drop(output);
            temp.as_file().sync_all()?;
            temp.persist(&self.path)?;
            Ok(())
        })();
        *self.error.lock().unwrap() = result
            .err()
            .map(|error| format!("Could not save Docker job history: {error}"));
    }
}
