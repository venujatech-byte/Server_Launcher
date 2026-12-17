//! Parse Docker log lines into the timestamp, severity, context, and message shown by the UI.

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Level {
    #[default]
    All,
    Info,
    Warn,
    Error,
}

pub(super) struct Line {
    pub(super) raw: String,
    pub(super) date: Option<chrono::NaiveDate>,
    pub(super) time: Option<String>,
    pub(super) level: Option<Level>,
    pub(super) postgres_level: Option<String>,
    pub(super) context: String,
    pub(super) message: String,
}

impl Line {
    pub(super) fn parse(raw: &str) -> Self {
        let (at, body) = raw
            .split_once(' ')
            .and_then(|(stamp, body)| {
                Some((chrono::DateTime::parse_from_rfc3339(stamp).ok()?, body))
            })
            .map_or((None, raw), |(at, body)| {
                (Some(at.with_timezone(&chrono::Utc)), body)
            });
        let entry = serde_json::from_str::<serde_json::Value>(body).ok();
        let field = |name: &str| entry.as_ref().and_then(|entry| entry[name].as_str());
        let postgres = body.split_once(" [").and_then(|(stamp, rest)| {
            chrono::NaiveDate::parse_from_str(stamp.get(..10)?, "%Y-%m-%d").ok()?;
            let (pid, rest) = rest.split_once("] ")?;
            pid.parse::<u32>().ok()?;
            let (level, message) = rest.split_once(':')?;
            let level = match level {
                "LOG" | "DEBUG" | "INFO" | "NOTICE" | "WARNING" | "ERROR" | "FATAL" | "PANIC" => {
                    level
                }
                _ => return None,
            };
            Some((pid, level, message.trim_start()))
        });
        let level = field("level")
            .or_else(|| postgres.map(|(_, level, _)| level))
            .and_then(|level| match level.to_ascii_lowercase().as_str() {
                "info" => Some(Level::Info),
                "warn" | "warning" => Some(Level::Warn),
                "error" | "fatal" | "critical" | "panic" => Some(Level::Error),
                _ => None,
            });
        Self {
            raw: raw.into(),
            date: at.map(|at| at.date_naive()),
            time: at.map(|at| at.format("%H:%M:%S%.3f").to_string()),
            level,
            postgres_level: postgres.map(|(_, level, _)| level.to_owned()),
            context: field("context")
                .or_else(|| postgres.map(|(pid, _, _)| pid))
                .unwrap_or_default()
                .into(),
            message: field("msg")
                .or_else(|| field("message"))
                .or_else(|| postgres.map(|(_, _, message)| message))
                .unwrap_or(body)
                .into(),
        }
    }
}

#[cfg(test)]
#[test]
fn formatted_logs_keep_plain_messages_and_parse_structured_severity() {
    let line = Line::parse(
        r#"2026-12-07T12:26:04.712Z {"level":"ERROR","context":"Database","msg":"failed"}"#,
    );
    assert_eq!(line.time.as_deref(), Some("12:26:04.712"));
    assert!(line.level == Some(Level::Error));
    assert_eq!(line.context, "Database");
    assert_eq!(line.message, "failed");
    assert_eq!(
        Line::parse("plain log message").message,
        "plain log message"
    );
}

#[cfg(test)]
#[test]
fn formatted_postgres_logs_keep_the_pid_and_severity() {
    let line = Line::parse(
        "2026-12-09T14:46:28.044Z 2026-12-09 14:46:28.044 UTC [30] LOG:  checkpoint complete",
    );
    assert_eq!(line.context, "30");
    assert_eq!(line.postgres_level.as_deref(), Some("LOG"));
    assert_eq!(line.message, "checkpoint complete");
}
