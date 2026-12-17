//! Check worker cancellation and retention of the last sample.

use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};

#[test]
fn pausing_cancels_the_worker_and_keeps_the_last_sample() {
    let (_sent, done) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let empty = FormattedValue {
        raw: String::new(),
        value: None,
    };
    let mut stats = Stats {
        pending: Some(Pending {
            latest: Arc::new(Mutex::new(None)),
            done,
            cancel: Arc::clone(&cancel),
        }),
        history: VecDeque::from([(
            Instant::now(),
            Sample {
                cpu: crate::docker::parse_formatted_percent("1%"),
                memory: empty.clone(),
                network: empty.clone(),
                block: empty,
            },
        )]),
        error: None,
        retry_at: Some(Instant::now()),
        ..Stats::default()
    };
    stats.pause();
    assert!(cancel.load(Ordering::Acquire));
    assert!(stats.retry_at.is_none());
    assert_eq!(stats.history.back().unwrap().1.cpu.value, Some(1.0));
}

#[test]
fn leaving_overview_cancels_the_one_shot_read() {
    let (_, receiver) = mpsc::channel();
    let read = Read::<Sample>::from_receiver(receiver);
    let canceled = read.cancellation_flag();
    let mut stats = Stats { overview: Some(read), ..Stats::default() };
    stats.pause();
    assert!(canceled.load(Ordering::Acquire));
}
