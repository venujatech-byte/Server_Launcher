fn reported_sensor_value(value: Option<f32>, decimals: usize) -> String {
    value
        .filter(|value| value.is_finite())
        .map(|value| format!("{value:.decimals$}"))
        .unwrap_or_else(|| "—".to_string())
}

fn reported_swap_usage(total_bytes: u64, usage_pct: f32) -> Option<f32> {
    (total_bytes > 0 && usage_pct.is_finite() && (0.0..=100.0).contains(&usage_pct))
        .then_some(usage_pct)
}

fn record_sensor_sample(
    history: &mut VecDeque<(Instant, Option<f32>)>,
    timestamp: Instant,
    value: Option<f32>,
) {
    while history.front().is_some_and(|sample| {
        timestamp.saturating_duration_since(sample.0) > Duration::from_secs(60)
    }) {
        history.pop_front();
    }
    if history.back().is_some_and(|sample| sample.0 >= timestamp) {
        return;
    }
    history.push_back((timestamp, value.filter(|value| value.is_finite())));
    if history.len() > 120 {
        history.pop_front();
    }
}

fn sensor_metric_history(
    ui: &Ui,
    host_id: Option<&str>,
    metric: &str,
    timestamp: Option<Instant>,
    value: Option<f32>,
) -> Vec<f32> {
    let id = egui::Id::new(("reported_sensor_history", host_id, metric));
    ui.ctx().data_mut(|data| {
        let history = data.get_temp_mut_or_default::<VecDeque<(Instant, Option<f32>)>>(id);
        update_sensor_history(history, timestamp, value);
        history
            .iter()
            .map(|sample| sample.1.unwrap_or(f32::NAN))
            .collect()
    })
}

fn update_sensor_history(
    history: &mut VecDeque<(Instant, Option<f32>)>,
    timestamp: Option<Instant>,
    value: Option<f32>,
) {
    if let Some(timestamp) = timestamp {
        record_sensor_sample(history, timestamp, value);
    } else {
        history.clear();
    }
}

#[cfg(test)]
mod sensor_history_tests {
    use super::*;

    #[test]
    fn missing_snapshot_clears_old_metric_samples() {
        let mut history = VecDeque::from([(Instant::now(), Some(42.0))]);
        update_sensor_history(&mut history, None, None);
        assert!(history.is_empty());
    }
}

fn sensor_freshness(age: Option<Duration>, interval_secs: u32, failed: bool) -> &'static str {
    if failed {
        return "ERROR";
    }
    if age.is_none() {
        return "LOADING";
    }
    if interval_secs == 0 {
        return "PAUSED";
    }
    if age.unwrap_or_default() > Duration::from_secs((interval_secs as u64 * 3).max(5)) {
        "STALE"
    } else {
        "LIVE"
    }
}

fn remote_sensor_due(age: Option<Duration>, interval_secs: u32, failed: bool) -> bool {
    match age {
        None => true,
        Some(_) if interval_secs == 0 => false,
        Some(age) => {
            age >= Duration::from_secs(if failed {
                (interval_secs as u64).max(5)
            } else {
                interval_secs as u64
            })
        }
    }
}

#[cfg(test)]
mod sensor_freshness_tests {
    use std::time::Duration;
    #[test]
    fn distinguishes_paused_failed_stale_and_retries() {
        assert_eq!(super::sensor_freshness(None, 1, false), "LOADING");
        assert_eq!(
            super::sensor_freshness(Some(Duration::from_secs(1)), 0, false),
            "PAUSED"
        );
        assert_eq!(
            super::sensor_freshness(Some(Duration::from_secs(6)), 1, false),
            "STALE"
        );
        assert_eq!(
            super::sensor_freshness(Some(Duration::from_secs(1)), 1, true),
            "ERROR"
        );
        assert!(!super::remote_sensor_due(
            Some(Duration::from_secs(2)),
            1,
            true
        ));
        assert!(super::remote_sensor_due(
            Some(Duration::from_secs(5)),
            1,
            true
        ));
        assert!(!super::remote_sensor_due(
            Some(Duration::from_secs(50)),
            0,
            true
        ));
    }
}
