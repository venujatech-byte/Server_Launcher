use crate::{
    launcher_logs::{self, Entry, Kind, Level, Machine, Source, Status, Stream},
    lucide,
};
use chrono::{
    DateTime, Duration as ChronoDuration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc,
};
use egui::{Color32, Context, FontFamily, FontId, RichText, Ui, Vec2};
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, HashMap},
    io::{self, BufWriter, Write},
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

const BACKGROUND: Color32 = Color32::from_rgb(15, 17, 23);
const PANEL: Color32 = Color32::from_rgb(22, 25, 34);
const RAISED: Color32 = Color32::from_rgb(30, 35, 48);
const ACCENT: Color32 = Color32::from_rgb(53, 132, 228);
const MUTED: Color32 = Color32::from_rgb(154, 164, 178);
const TEXT: Color32 = Color32::from_rgb(230, 233, 238);
const GREEN: Color32 = Color32::from_rgb(81, 210, 160);
const AMBER: Color32 = Color32::from_rgb(245, 183, 90);
const RED: Color32 = Color32::from_rgb(255, 154, 154);
const BLUE_TEXT: Color32 = Color32::from_rgb(143, 187, 245);
const CMD_TEXT: Color32 = Color32::from_rgb(201, 176, 255);
const DANGER: Color32 = Color32::from_rgb(42, 26, 30);
const ROW_HEIGHT: f32 = 29.0;
const MIN_WINDOW_WIDTH: f32 = 420.0;
const MIN_WINDOW_HEIGHT: f32 = 400.0;
const FILTER_SIDEBAR_MIN_WIDTH: f32 = 760.0;
const COMPACT_LIST_WIDTH: f32 = 600.0;
const LIVE_REFRESH: Duration = Duration::from_millis(350);
const SCROLL_IDLE: Duration = Duration::from_millis(150);
const LINE_LIMIT: usize = 10_000;

#[derive(Default)]
pub(crate) struct LogsWindow {
    state: Arc<Mutex<Viewer>>,
}

fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("launcher-activity-logs")
}

type Titlebar = fn(&Context, &crate::theme::ThemePalette, &str) -> bool;

impl LogsWindow {
    #[cfg(target_os = "linux")]
    pub(crate) fn idle_for_close(&self) -> bool {
        self.state.try_lock().is_ok_and(|s| !s.open)
    }

    pub(crate) fn open(
        &mut self,
        ctx: &Context,
        machine: Machine,
        caption: String,
        servers: impl IntoIterator<Item = String>,
    ) {
        let mut state = self.state.lock().unwrap();
        let was_open = state.open;
        if !was_open || state.machine != machine {
            state.select_machine(machine);
        }
        state.caption = caption;
        state.configured_servers = servers.into_iter().collect();
        state.refresh_server_names();
        if was_open {
            ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Focus);
        } else {
            ctx.request_repaint();
        }
    }

    pub(crate) fn set_machines(&mut self, machines: Vec<(Machine, String, Vec<String>)>) {
        self.state.lock().unwrap().machines = machines;
    }

    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        titlebar: Option<(Titlebar, crate::theme::ThemePalette)>,
    ) {
        let title = {
            let state = self.state.lock().unwrap();
            if !state.open {
                return;
            }
            format!("Logs / {}", state.caption)
        };
        // Native eframe can render a deferred viewport while the parent is minimized.
        let state = self.state.clone();
        ctx.show_viewport_deferred(
            viewport_id(),
            egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([1040.0, 720.0])
                .with_min_inner_size([MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT])
                .with_resizable(true)
                .with_decorations(titlebar.is_none())
                .with_transparent(cfg!(target_os = "linux") && titlebar.is_some()),
            move |ctx, class| {
                if class == egui::ViewportClass::Embedded {
                    return;
                }
                if let Ok(mut state) = state.try_lock() {
                    if state.open {
                        if let Some((draw, palette)) = &titlebar {
                            #[cfg(target_os = "linux")]
                            crate::window_chrome::round_corners(ctx);
                            if draw(ctx, palette, &format!("Logs / {}", state.caption)) {
                                state.open = false;
                            } else {
                                resize_viewport(ctx);
                            }
                        }
                        if state.open {
                            state.render(ctx);
                        }
                        if !state.open {
                            state.release_machine();
                            // The parent owns this viewport and must stop declaring it.
                            ctx.request_repaint_of(egui::ViewportId::ROOT);
                        }
                    }
                }
            },
        );
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Chip {
    #[default]
    All,
    Commands,
    Output,
    Level(Level),
}

const CHIPS: [(Chip, &str); 7] = [
    (Chip::All, "All"),
    (Chip::Commands, "Commands"),
    (Chip::Output, "Output"),
    (Chip::Level(Level::Info), "Info"),
    (Chip::Level(Level::Warn), "Warn"),
    (Chip::Level(Level::Error), "Error"),
    (Chip::Level(Level::Debug), "Debug"),
];

impl Chip {
    fn includes(self, entry: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Commands => entry.kind == Kind::Command,
            Self::Output => entry.kind == Kind::Output,
            Self::Level(level) => entry.level == level,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Range {
    QuarterHour,
    Hour,
    #[default]
    Today,
    Week,
    Custom,
    Recent,
    All,
}

const RANGES: [(Range, &str); 7] = [
    (Range::QuarterHour, "Last 15 min"),
    (Range::Hour, "Last hour"),
    (Range::Today, "Today"),
    (Range::Week, "Last 7 days"),
    (Range::Custom, "Custom range"),
    (Range::Recent, "Last 24 hours"),
    (Range::All, "All retained"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Group {
    #[default]
    None,
    Server,
    Command,
    Level,
}

const GROUPS: [(Group, &str); 4] = [
    (Group::None, "None"),
    (Group::Server, "Server"),
    (Group::Command, "Command run"),
    (Group::Level, "Level"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Time,
    Level,
    Server,
    Duration,
    Exit,
}

const SORTS: [(Sort, &str); 5] = [
    (Sort::Time, "Time"),
    (Sort::Level, "Level"),
    (Sort::Server, "Server"),
    (Sort::Duration, "Duration"),
    (Sort::Exit, "Exit code"),
];

const STATUSES: [(Status, &str); 3] = [
    (Status::Success, "Success"),
    (Status::Failed, "Failed"),
    (Status::Running, "Running"),
];

#[derive(Clone, Default, PartialEq, Eq)]
struct Filters {
    query: String,
    match_case: bool,
    regex: bool,
    range: Range,
    from: String,
    until: String,
    servers: BTreeSet<String>,
    sources: BTreeSet<Source>,
    statuses: BTreeSet<Status>,
    chip: Chip,
    group: Group,
    sort: Sort,
    oldest: bool,
}

impl Filters {
    fn active(&self) -> usize {
        usize::from(!self.query.is_empty())
            + usize::from(self.range != Range::Today)
            + usize::from(!self.servers.is_empty())
            + usize::from(!self.sources.is_empty())
            + usize::from(!self.statuses.is_empty())
            + usize::from(self.chip != Chip::All)
    }

    fn bounds(&self) -> Result<(Option<DateTime<Utc>>, Option<DateTime<Utc>>), &'static str> {
        let now = Utc::now();
        let since = match self.range {
            Range::Recent => now - ChronoDuration::hours(24),
            Range::QuarterHour => now - ChronoDuration::minutes(15),
            Range::Hour => now - ChronoDuration::hours(1),
            Range::Today => Local::now()
                .date_naive()
                .and_hms_opt(0, 0, 0)
                .and_then(|date| Local.from_local_datetime(&date).earliest())
                .map_or(now - ChronoDuration::hours(24), |date| {
                    date.with_timezone(&Utc)
                }),
            Range::Week => now - ChronoDuration::days(7),
            Range::All => return Ok((None, None)),
            Range::Custom => {
                let (start, end) = (parse_date(&self.from)?, parse_date(&self.until)?);
                if matches!((start, end), (Some(start), Some(end)) if start > end) {
                    return Err("Start time must come before end time.");
                }
                return Ok((start, end));
            }
        };
        Ok((Some(since), None))
    }
}

fn parse_date(text: &str) -> Result<Option<DateTime<Utc>>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if let Ok(date) = DateTime::parse_from_rfc3339(text) {
        return Ok(Some(date.with_timezone(&Utc)));
    }
    let local = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M")
        .ok()
        .or_else(|| {
            NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
        });
    local
        .and_then(|value| Local.from_local_datetime(&value).earliest())
        .map(|date| Some(date.with_timezone(&Utc)))
        .ok_or("Use YYYY-MM-DD HH:MM or an ISO 8601 timestamp.")
}

enum Search {
    Empty,
    Exact(String),
    Regex(regex::Regex),
}

impl Search {
    fn new(filters: &Filters) -> Result<Self, String> {
        if filters.query.is_empty() {
            return Ok(Self::Empty);
        }
        if filters.regex {
            return regex::RegexBuilder::new(&filters.query)
                .case_insensitive(!filters.match_case)
                .build()
                .map(Self::Regex)
                .map_err(|error| {
                    format!(
                        "Invalid regex: {}",
                        error
                            .to_string()
                            .lines()
                            .last()
                            .unwrap_or("invalid pattern")
                    )
                });
        }
        if filters.match_case {
            Ok(Self::Exact(filters.query.clone()))
        } else {
            regex::RegexBuilder::new(&regex::escape(&filters.query))
                .case_insensitive(true)
                .build()
                .map(Self::Regex)
                .map_err(|error| error.to_string())
        }
    }

    fn matches(&self, text: &str) -> bool {
        match self {
            Self::Empty => true,
            Self::Exact(query) => text.contains(query),
            Self::Regex(query) => query.is_match(text),
        }
    }
}

type Entries = Arc<Vec<Arc<Entry>>>;

#[derive(Default)]
struct Results {
    entries: Vec<Arc<Entry>>,
    servers: BTreeMap<String, usize>,
    sources: BTreeMap<Source, usize>,
    statuses: BTreeMap<Status, usize>,
    levels: [usize; 7],
    total: usize,
    indices_by_id: HashMap<u64, usize>,
    output: HashMap<u64, Vec<Arc<Entry>>>,
}

fn server_name(entry: &Entry) -> &str {
    entry.server.as_deref().unwrap_or(match entry.source {
        Source::Launcher => "launcher",
        Source::ServerProcess => "server process",
        Source::System => "system",
        Source::ServiceManager => "service manager",
        Source::RemoteDesktop => "remote desktop",
    })
}

fn run_id(entry: &Entry) -> Option<u64> {
    entry
        .run_id
        .or_else(|| entry.command.as_ref().map(|run| run.run_id))
}

fn filter_entries(all: &[Arc<Entry>], filters: &Filters) -> Result<Results, String> {
    let search = Search::new(filters)?;
    let (since, until) = filters.bounds().map_err(str::to_owned)?;
    let start = all.partition_point(|entry| since.is_some_and(|since| entry.ts < since));
    let end = all.partition_point(|entry| until.is_none_or(|until| entry.ts <= until));
    let scope = &all[start..end];
    let mut results = Results {
        total: scope.len(),
        ..Default::default()
    };
    // A run may start before the selected interval. Only status exclusions
    // require looking up such a parent for the output inside that interval.
    let mut statuses = HashMap::new();
    if !filters.statuses.is_empty() {
        for run in all[..end].iter().filter_map(|e| e.command.as_ref()) {
            statuses.insert(run.run_id, run.status);
        }
    }
    let mut matching_output = BTreeSet::new();
    if !matches!(search, Search::Empty) {
        for entry in scope {
            if entry.kind == Kind::Output && search.matches(&entry.message) {
                if let Some(id) = run_id(entry) {
                    matching_output.insert(id);
                }
            }
        }
    }
    for entry in scope {
        let id = run_id(entry);
        if !(search.matches(&entry.message)
            || entry.kind == Kind::Command && id.is_some_and(|id| matching_output.contains(&id)))
        {
            continue;
        }
        let status = entry
            .command
            .as_ref()
            .map(|run| run.status)
            .or_else(|| id.and_then(|id| statuses.get(&id).copied()))
            .map(|status| {
                if status == Status::Killed {
                    Status::Failed
                } else {
                    status
                }
            });
        let chip_matches = filters.chip.includes(entry);
        let source_matches = !filters.sources.contains(&entry.source);
        let server_matches = entry
            .server
            .as_ref()
            .is_none_or(|s| !filters.servers.contains(s));
        let status_matches = status.is_none_or(|s| !filters.statuses.contains(&s));
        if chip_matches && server_matches && status_matches {
            *results.sources.entry(entry.source).or_default() += 1;
        }
        if chip_matches && source_matches && status_matches {
            if let Some(server) = &entry.server {
                if let Some(count) = results.servers.get_mut(server) {
                    *count += 1;
                } else {
                    results.servers.insert(server.clone(), 1);
                }
            }
        }
        if chip_matches && source_matches && server_matches && entry.kind == Kind::Command {
            if let Some(status) = status {
                *results.statuses.entry(status).or_default() += 1;
            }
        }
        if !(source_matches && server_matches && status_matches) {
            continue;
        }
        results.levels[0] += 1;
        match entry.kind {
            Kind::Command => results.levels[1] += 1,
            Kind::Output => results.levels[2] += 1,
            Kind::Log => {}
        }
        results.levels[match entry.level {
            Level::Info => 3,
            Level::Warn => 4,
            Level::Error => 5,
            Level::Debug => 6,
        }] += 1;
        if chip_matches {
            if let Some(run) = &entry.command {
                results.output.entry(run.run_id).or_default();
            }
            results.entries.push(entry.clone());
        }
    }
    // Keep command context in chronological order for expansion and copy.
    // Never clone unrelated history or lines outside the selected interval.
    if !results.output.is_empty() {
        for entry in scope {
            if entry.kind == Kind::Output {
                if let Some(lines) = run_id(entry).and_then(|id| results.output.get_mut(&id)) {
                    lines.push(entry.clone());
                }
            }
        }
    }
    if filters.group == Group::None && filters.sort == Sort::Time {
        if !filters.oldest {
            results.entries.reverse();
        }
    } else {
        results.entries.sort_unstable_by(|left, right| {
            let grouped = match filters.group {
                Group::None => Ordering::Equal,
                Group::Server => server_name(left).cmp(server_name(right)),
                Group::Command => run_id(left).cmp(&run_id(right)),
                Group::Level => left.level.cmp(&right.level),
            };
            grouped.then_with(|| {
                let order = compare_entries(left, right, filters.sort);
                if filters.oldest {
                    order
                } else {
                    order.reverse()
                }
            })
        });
    }
    results.indices_by_id = results
        .entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.id, index))
        .collect();
    Ok(results)
}

fn compare_entries(left: &Entry, right: &Entry, sort: Sort) -> Ordering {
    match sort {
        Sort::Time => Ordering::Equal,
        Sort::Level => left.level.cmp(&right.level),
        Sort::Server => server_name(left).cmp(server_name(right)),
        Sort::Duration => left
            .command
            .as_ref()
            .and_then(|run| run.duration_ms)
            .cmp(&right.command.as_ref().and_then(|run| run.duration_ms)),
        Sort::Exit => left
            .command
            .as_ref()
            .and_then(|run| run.exit_code)
            .cmp(&right.command.as_ref().and_then(|run| run.exit_code)),
    }
    .then(left.ts.cmp(&right.ts))
    .then(left.id.cmp(&right.id))
}

#[derive(Clone, Copy)]
enum Row {
    Group(usize),
    Entry(usize),
    Command(usize),
    OutputHeader(u64),
    OutputLine(u64, usize),
}

fn build_rows(results: &Results, group: Group, expanded: &BTreeSet<u64>) -> Vec<Row> {
    let mut rows = Vec::with_capacity(results.entries.len());
    let mut previous: Option<&Entry> = None;
    for (index, entry) in results.entries.iter().enumerate() {
        if group != Group::None
            && previous.is_none_or(|previous| match group {
                Group::None => false,
                Group::Server => server_name(previous) != server_name(entry),
                Group::Command => run_id(previous) != run_id(entry),
                Group::Level => previous.level != entry.level,
            })
        {
            rows.push(Row::Group(index));
        }
        previous = Some(entry);
        rows.push(Row::Entry(index));
        if let Some(id) = entry.command.as_ref().map(|run| run.run_id) {
            if expanded.contains(&id) {
                rows.push(Row::Command(index));
                rows.push(Row::OutputHeader(id));
                if let Some(lines) = results.output.get(&id) {
                    rows.extend((0..lines.len()).map(|index| Row::OutputLine(id, index)));
                }
            }
        }
    }
    rows
}

#[derive(Clone, PartialEq)]
struct LayoutKey {
    expanded: BTreeSet<u64>,
    wrap: bool,
    metrics: (f32, bool, f32, f32),
}

fn size_rows(rows: &[Row], results: &Results, layout: &LayoutKey) -> Vec<f32> {
    let mut positions = Vec::with_capacity(rows.len() + 1);
    positions.push(0.0);
    let (width, timestamps, glyph_width, line_height) = layout.metrics;
    let compact = width < COMPACT_LIST_WIDTH;
    let padding = if compact { 10.0 } else { 18.0 };
    let metadata_width: f32 = log_columns(width, timestamps)
        .map(|(_, width)| if width > 0.0 { width + 6.0 } else { 0.0 })
        .into_iter()
        .sum();
    let message_width = width - padding * 2.0 - metadata_width;
    let output_width = width - padding - output_indent(width, timestamps) - 24.0 - 32.0;
    // A conservative width estimate keeps large wrapped histories virtualized.
    let wrapped_height = |message: &str, width: f32| {
        let (preview, truncated) = limited(message);
        let capacity = ((width - if truncated { 80.0 } else { 0.0 }) / glyph_width)
            .floor()
            .max(1.0) as usize;
        // Split only the preview so newline-heavy entries cannot add phantom rows.
        let lines = preview
            .split('\n')
            .map(|line| line.len().div_ceil(capacity).max(1))
            .sum::<usize>();
        lines as f32 * line_height + 6.0
    };
    let mut end = 0.0;
    for row in rows {
        end += match *row {
            Row::Entry(index) if layout.wrap => {
                let entry = &results.entries[index];
                let command_controls = if compact { 103.0 } else { 145.0 };
                let width = message_width
                    - if entry.command.is_some() {
                        command_controls
                    } else {
                        0.0
                    };
                ROW_HEIGHT.max(wrapped_height(&entry.message, width))
            }
            Row::Entry(_) => ROW_HEIGHT,
            Row::Group(_) => 25.0,
            Row::Command(index) => {
                let message = detail_text(&results.entries[index]);
                let details = if limited(&message).1 { 24.0 } else { 0.0 };
                wrapped_height(&message, output_width - 15.0).max(30.0) + details
            }
            Row::OutputHeader(_) => 27.0,
            Row::OutputLine(run, index) if layout.wrap => {
                let entry = &results.output[&run][index];
                17.0_f32.max(wrapped_height(&entry.message, output_width))
            }
            Row::OutputLine(_, _) => 17.0,
        };
        positions.push(end);
    }
    positions
}

type FilterReply = (
    Filters,
    u64,
    Entries,
    LayoutKey,
    Result<(Arc<Results>, Vec<Row>, Vec<f32>), String>,
);

fn retire(value: impl Send + 'static) {
    static RETIRE: OnceLock<mpsc::Sender<Box<dyn Send>>> = OnceLock::new();
    let sender = RETIRE.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Box<dyn Send>>();
        std::thread::spawn(move || {
            for value in receiver {
                drop(value);
            }
        });
        sender
    });
    let _ = sender.send(Box::new(value));
}

struct Viewer {
    open: bool,
    machine: Machine,
    caption: String,
    machines: Vec<(Machine, String, Vec<String>)>,
    show_filters: bool,
    scroll_generation: u64,
    paused: bool,
    auto_scroll: bool,
    wrap: bool,
    timestamps: bool,
    confirm_clear: bool,
    filters: Filters,
    draft: String,
    edited: Option<Instant>,
    entries: Entries,
    revision: u64,
    applied: Option<Filters>,
    task: Option<mpsc::Receiver<FilterReply>>,
    next_poll: Instant,
    loading: Option<mpsc::Receiver<io::Result<()>>>,
    history_error: Option<String>,
    last_scroll: Option<Instant>,
    last_filter: DateTime<Local>,
    new_logs: bool,
    export_task: Option<mpsc::Receiver<String>>,
    copy_task: Option<mpsc::Receiver<String>>,
    error: Option<String>,
    notice: Option<String>,
    results: Arc<Results>,
    selected: Option<u64>,
    expanded: BTreeSet<u64>,
    rows: Vec<Row>,
    row_positions: Vec<f32>,
    laid_out: Option<LayoutKey>,
    wrap_metrics: (f32, bool, f32, f32),
    detail: Option<String>,
    history_from: Option<DateTime<Utc>>,
    configured_servers: BTreeSet<String>,
    server_names: Vec<String>,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            open: false,
            machine: Machine::Local,
            caption: String::new(),
            machines: Vec::new(),
            show_filters: true,
            scroll_generation: 0,
            paused: false,
            auto_scroll: true,
            wrap: false,
            timestamps: true,
            confirm_clear: false,
            filters: Filters::default(),
            draft: String::new(),
            edited: None,
            entries: Arc::default(),
            revision: 0,
            applied: None,
            task: None,
            next_poll: Instant::now(),
            loading: None,
            history_error: None,
            last_scroll: None,
            last_filter: Local::now(),
            new_logs: true,
            export_task: None,
            copy_task: None,
            error: None,
            notice: None,
            results: Arc::default(),
            selected: None,
            expanded: BTreeSet::new(),
            rows: Vec::new(),
            row_positions: vec![0.0],
            laid_out: None,
            wrap_metrics: (760.0, true, 7.5, 16.0),
            detail: None,
            history_from: None,
            configured_servers: BTreeSet::new(),
            server_names: Vec::new(),
        }
    }
}

impl Viewer {
    fn layout_key(&self) -> LayoutKey {
        LayoutKey {
            expanded: self.expanded.clone(),
            wrap: self.wrap,
            metrics: self.wrap_metrics,
        }
    }

    fn refresh_server_names(&mut self) {
        let mut names: BTreeSet<&String> = self.results.servers.keys().collect();
        names.extend(&self.configured_servers);
        names.extend(&self.filters.servers);
        self.server_names = names.into_iter().cloned().collect();
    }

    fn poll(&mut self, ctx: &Context) {
        match self.task.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok((filters, revision, entries, layout, result))) => {
                self.task = None;
                if self.filters != filters {
                    retire((entries, result));
                } else {
                    self.applied = Some(filters);
                    self.new_logs |= revision != self.revision;
                    self.revision = revision;
                    retire(std::mem::replace(&mut self.entries, entries));
                    match result {
                        Ok((result, rows, positions)) => {
                            self.error = None;
                            if !Arc::ptr_eq(&self.results, &result) {
                                retire(std::mem::replace(&mut self.results, result));
                                self.refresh_server_names();
                            }
                            self.rows = rows;
                            self.row_positions = positions;
                            self.laid_out = Some(layout);
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.task = None,
            _ => {}
        }
        match self.export_task.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(notice)) => {
                self.notice = Some(notice);
                self.export_task = None;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.export_task = None,
            _ => {}
        }
        match self.copy_task.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(text)) => {
                self.copy_task = None;
                ctx.copy_text(text);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.copy_task = None,
            _ => {}
        }
        let now = Instant::now();
        if self
            .edited
            .is_some_and(|changed| now.duration_since(changed) >= Duration::from_millis(150))
        {
            self.edited = None;
            self.filters.query.clone_from(&self.draft);
        }
        if self.task.is_some() {
            return;
        }
        let layout = self.layout_key();
        let layout_changed = self.laid_out.as_ref() != Some(&layout);
        let manual_refresh = match self.loading.as_ref().map(mpsc::Receiver::try_recv) {
            None | Some(Err(mpsc::TryRecvError::Empty)) => false,
            Some(reply) => {
                self.history_error = match reply {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(format!(
                        "Could not read saved logs: {error}. Refresh to retry."
                    )),
                    Err(_) => Some("Saved log read canceled. Refresh to retry.".into()),
                };
                self.loading = None;
                self.applied = None;
                true
            }
        };
        let filter_changed = self.applied.as_ref() != Some(&self.filters);
        let refresh_due = manual_refresh || (!self.paused && now >= self.next_poll);
        let wider = filter_changed
            && self
                .filters
                .bounds()
                .is_ok_and(|(from, _)| from < self.history_from);
        if self.loading.is_none()
            && (wider
                || refresh_due
                    && !manual_refresh
                    && self.history_error.is_none()
                    && launcher_logs::history_due(&self.machine))
        {
            self.reload_history();
        }
        if refresh_due {
            self.next_poll = now
                + if self.entries.len() >= 30_000 {
                    Duration::from_secs(1)
                } else {
                    LIVE_REFRESH
                };
        }
        let scope_revision = if refresh_due {
            launcher_logs::revision(&self.machine)
        } else {
            Some(self.revision)
        };
        let changed = scope_revision.is_some_and(|revision| revision != self.revision);
        let wall_now = if refresh_due || filter_changed {
            Local::now()
        } else {
            self.last_filter
        };
        let expired = match self.filters.range {
            Range::Today => wall_now.date_naive() != self.last_filter.date_naive(),
            Range::Custom | Range::All => false,
            _ => wall_now.signed_duration_since(self.last_filter) >= ChronoDuration::seconds(5),
        };
        let refilter = manual_refresh || filter_changed || (refresh_due && (changed || expired));
        if !refilter && (!layout_changed || self.error.is_some()) {
            return;
        }
        let (send, receive) = mpsc::channel();
        let revision = self.revision;
        let entries = self.entries.clone();
        let results = self.results.clone();
        let fetch_entries = !self.paused || manual_refresh;
        let machine = self.machine.clone();
        let filters = self.filters.clone();
        let ctx = ctx.clone();
        self.task = Some(receive);
        if refilter {
            self.last_filter = wall_now;
        }
        launcher_core::runtime_work::spawn(move || {
            let (revision, entries) =
                if refilter && fetch_entries && launcher_logs::revision(&machine) != Some(revision)
                {
                    let (revision, entries) = launcher_logs::snapshot(&machine);
                    (revision, Arc::new(entries))
                } else {
                    (revision, entries)
                };
            let result = if refilter {
                filter_entries(&entries, &filters).map(Arc::new)
            } else {
                Ok(results)
            }
            .map(|results| {
                let rows = build_rows(&results, filters.group, &layout.expanded);
                let positions = size_rows(&rows, &results, &layout);
                (results, rows, positions)
            });
            let _ = send.send((filters, revision, entries, layout, result));
            ctx.request_repaint_of(viewport_id());
        });
    }

    fn render(&mut self, ctx: &Context) {
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if ctx.input(|input| input.viewport().close_requested())
            || (escape && self.detail.is_none())
        {
            self.open = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if escape {
            self.detail = None;
        }
        if ctx.input(|input| input.raw_scroll_delta != Vec2::ZERO) {
            self.last_scroll = Some(Instant::now());
        }
        let scroll_idle = self
            .last_scroll
            .map(|scroll| SCROLL_IDLE.saturating_sub(scroll.elapsed()))
            .unwrap_or_default();
        if scroll_idle.is_zero() {
            self.poll(ctx);
        } else {
            // Keep the visible rows stable until a burst of wheel input ends.
            ctx.request_repaint_after(scroll_idle);
        }

        let compact = ctx.screen_rect().width() < FILTER_SIDEBAR_MIN_WIDTH;
        let side_margin = if compact { 12.0 } else { 20.0 };
        egui::TopBottomPanel::top("logs-toolbar")
            .frame(panel_frame(BACKGROUND).inner_margin(egui::Margin {
                left: side_margin,
                right: side_margin,
                top: 8.0,
                bottom: if compact { 6.0 } else { 12.0 },
            }))
            .show(ctx, |ui| {
                style(ui);
                self.header(ui, compact);
                ui.add_space(4.0);
                self.search_row(ui);
                if let Some(error) = self.error.as_ref().or(self.history_error.as_ref()) {
                    ui.add(egui::Label::new(RichText::new(error).color(RED)).truncate())
                        .on_hover_text(error);
                }
                if let Some(warning) = launcher_logs::warning() {
                    ui.label(RichText::new(warning).color(AMBER));
                }
                ui.add_space(4.0);
                self.levels(ui);
            });
        egui::TopBottomPanel::bottom("logs-footer")
            .frame(panel_frame(BACKGROUND).inner_margin(egui::Margin::symmetric(side_margin, 6.0)))
            .show(ctx, |ui| {
                style(ui);
                self.footer(ui);
            });

        if self.show_filters && !compact {
            egui::SidePanel::left("logs-filters")
                .exact_width(184.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(panel_frame(BACKGROUND).inner_margin(egui::Margin {
                    left: 12.0,
                    right: 0.0,
                    top: 0.0,
                    bottom: 12.0,
                }))
                .show(ctx, |ui| {
                    style(ui);
                    card(PANEL)
                        .inner_margin(egui::Margin::same(16.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| self.sidebar(ui));
                        });
                });
        }
        egui::CentralPanel::default()
            .frame(panel_frame(BACKGROUND).inner_margin(egui::Margin {
                left: 12.0,
                right: 12.0,
                top: 0.0,
                bottom: 12.0,
            }))
            .show(ctx, |ui| {
                style(ui);
                card(PANEL)
                    .inner_margin(egui::Margin::ZERO)
                    .show(ui, |ui| self.list(ui));
            });

        if self.confirm_clear {
            egui::Window::new("Clear logs?")
                .collapsible(false)
                .resizable(false)
                .frame(card(PANEL))
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    style(ui);
                    ui.label(format!(
                        "This removes current and saved logs for {}.",
                        self.caption
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.confirm_clear = false;
                        }
                        if ui.add(danger_button("Clear logs")).clicked() {
                            launcher_logs::clear_scope(&self.machine);
                            retire(std::mem::take(&mut self.results));
                            retire(std::mem::take(&mut self.entries));
                            retire(self.task.take());
                            self.loading = None;
                            self.history_error = None;
                            self.rows.clear();
                            self.expanded.clear();
                            self.applied = None;
                            self.laid_out = None;
                            self.selected = None;
                            self.detail = None;
                            self.paused = false;
                            self.confirm_clear = false;
                            self.refresh_server_names();
                        }
                    });
                });
        }
        if let Some(detail) = &self.detail {
            let screen = ctx.screen_rect();
            let width = (screen.width() - 56.0).min(660.0);
            let mut close = false;
            egui::Window::new("Log details")
                .title_bar(false)
                .default_height(0.0)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .frame(card(PANEL).inner_margin(egui::Margin::same(16.0)))
                .show(ctx, |ui| {
                    style(ui);
                    ui.set_width(width);
                    ui.label(RichText::new("Log details").size(15.0).strong().color(TEXT));
                    ui.add_space(6.0);
                    card(BACKGROUND)
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height((screen.height() - 180.0).min(420.0))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(log_line(
                                            detail,
                                            TEXT,
                                            ui.available_width(),
                                            true,
                                        ))
                                        .selectable(true),
                                    );
                                });
                        });
                    ui.add_space(8.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 26.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            close = control(ui, "Close", false, [64.0, 26.0]).clicked();
                            if control(ui, "Copy", true, [64.0, 26.0]).clicked() {
                                ui.ctx().copy_text(detail.clone());
                            }
                        },
                    );
                });
            if close {
                self.detail = None;
            }
        }
        if scroll_idle.is_zero() {
            if self.task.is_some() || self.loading.is_some() {
                ctx.request_repaint_after(LIVE_REFRESH);
            } else if !self.paused {
                ctx.request_repaint_after(
                    self.next_poll
                        .saturating_duration_since(Instant::now())
                        .max(Duration::from_millis(16)),
                );
            }
            if self.task.is_none()
                && self.loading.is_none()
                && (self.applied.as_ref() != Some(&self.filters)
                    || (self.error.is_none() && self.laid_out.as_ref() != Some(&self.layout_key())))
            {
                ctx.request_repaint();
            }
        }
        if let Some(edited) = self.edited.filter(|_| self.task.is_none()) {
            ctx.request_repaint_after(
                Duration::from_millis(150)
                    .saturating_sub(edited.elapsed())
                    .max(scroll_idle),
            );
        }
    }

    fn header(&mut self, ui: &mut Ui, compact: bool) {
        let mut next = None;
        ui.horizontal(|ui| {
            let machine_width = ui.available_width().min(176.0);
            ui.allocate_ui_with_layout(
                Vec2::new(machine_width, 24.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    egui::ComboBox::from_id_salt("logs-machine")
                        .width(machine_width)
                        .truncate()
                        .selected_text(&self.caption)
                        .show_ui(ui, |ui| {
                            for (index, (machine, label, _)) in self.machines.iter().enumerate() {
                                if ui
                                    .selectable_label(machine == &self.machine, label)
                                    .clicked()
                                    && machine != &self.machine
                                {
                                    next = Some(index);
                                }
                            }
                        })
                        .response
                        .on_hover_text(&self.caption);
                },
            );
            if compact {
                let button = control(ui, "Filters", false, [0.0, 24.0]);
                let popup = button.id.with("filters");
                if button.clicked() {
                    ui.memory_mut(|memory| memory.toggle_popup(popup));
                }
                egui::popup::popup_below_widget(
                    ui,
                    popup,
                    &button,
                    egui::popup::PopupCloseBehavior::CloseOnClickOutside,
                    |ui| {
                        style(ui);
                        ui.set_width(208.0);
                        let height = (ui.ctx().screen_rect().height() - 108.0).max(140.0);
                        egui::ScrollArea::vertical()
                            .max_height(height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| self.sidebar(ui));
                    },
                );
            } else {
                let text = if self.show_filters {
                    "Hide filters"
                } else {
                    "Show filters"
                };
                if control(ui, text, self.show_filters, [0.0, 24.0]).clicked() {
                    self.show_filters = !self.show_filters;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let refresh =
                    icon_button(ui, lucide::REFRESH_CW, "Refresh logs", None, [26.0, 24.0]);
                if refresh.clicked() && self.loading.is_none() {
                    self.reload_history();
                    ui.ctx().request_repaint();
                }
                ui.label(RichText::new(if self.paused { "Paused" } else { "Live" }).color(MUTED));
                ui.label(
                    RichText::new("●")
                        .color(if self.paused { AMBER } else { GREEN })
                        .size(9.0),
                );
            });
        });
        if let Some(index) = next {
            let (machine, caption, servers) = self.machines[index].clone();
            self.select_machine(machine);
            self.caption = caption;
            self.configured_servers = servers.into_iter().collect();
            self.refresh_server_names();
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            ui.ctx().request_repaint();
        }
    }

    fn search_row(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let stacked = ui.available_width() < 590.0;
            let search_width = ui.available_width() - if stacked { 0.0 } else { 367.0 };
            let search = ui.add_sized(
                [search_width, 28.0],
                egui::TextEdit::singleline(&mut self.draft)
                    .hint_text(RichText::new("Search messages, commands and output…").color(MUTED))
                    .margin(egui::Margin::symmetric(12.0, 4.0))
                    .min_size(Vec2::new(search_width, 28.0))
                    .vertical_align(egui::Align::Center),
            );
            search.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Search logs")
            });
            if ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::F)) {
                search.request_focus();
            }
            if search.changed() {
                self.edited = Some(Instant::now());
            }
            if stacked {
                ui.end_row();
            }
            let case = control(ui, "Aa", self.filters.match_case, [30.0, 30.0])
                .on_hover_text("Match case");
            case.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Button,
                    true,
                    self.filters.match_case,
                    "Match case",
                )
            });
            if case.clicked() {
                self.filters.match_case = !self.filters.match_case;
            }
            let regex = control(ui, ".*", self.filters.regex, [29.0, 30.0])
                .on_hover_text("Use regular expression");
            regex.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Button,
                    true,
                    self.filters.regex,
                    "Use regular expression",
                )
            });
            if regex.clicked() {
                self.filters.regex = !self.filters.regex;
            }
            ui.label(RichText::new("Time").color(MUTED));
            select(ui, "logs-range", &mut self.filters.range, &RANGES, 136.0);
            if control(
                ui,
                if self.paused {
                    "Resume live"
                } else {
                    "Pause live"
                },
                true,
                [80.0, 28.0],
            )
            .clicked()
            {
                self.paused = !self.paused;
                if self.paused {
                    retire(self.task.take());
                }
            }
        });
        if self.filters.range == Range::Custom {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Local time").color(MUTED));
                let width =
                    ((ui.available_width() - ui.spacing().item_spacing.x) * 0.5).clamp(80.0, 165.0);
                ui.add_sized(
                    [width, 24.0],
                    egui::TextEdit::singleline(&mut self.filters.from)
                        .hint_text("From YYYY-MM-DD HH:MM")
                        .vertical_align(egui::Align::Center),
                );
                ui.add_sized(
                    [width, 24.0],
                    egui::TextEdit::singleline(&mut self.filters.until)
                        .hint_text("To YYYY-MM-DD HH:MM")
                        .vertical_align(egui::Align::Center),
                );
            });
        }
    }

    fn release_machine(&mut self) {
        launcher_logs::release_history(&self.machine);
        let idle = Self {
            machines: std::mem::take(&mut self.machines),
            show_filters: self.show_filters,
            wrap: self.wrap,
            timestamps: self.timestamps,
            scroll_generation: self.scroll_generation.wrapping_add(1),
            ..Self::default()
        };
        retire(std::mem::replace(self, idle));
    }

    fn select_machine(&mut self, machine: Machine) {
        if self.open {
            self.release_machine();
        }
        self.open = true;
        self.machine = machine;
        self.reload_history();
    }

    fn reload_history(&mut self) {
        if let Ok((from, _)) = self.filters.bounds() {
            self.history_from = from;
            self.loading = Some(launcher_logs::request_history(&self.machine, from));
        }
    }

    fn levels(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (index, (chip, label)) in CHIPS.into_iter().enumerate() {
                let text = format!("{label}  {}", self.results.levels[index]);
                if control(ui, &text, self.filters.chip == chip, [0.0, 26.0]).clicked() {
                    self.filters.chip = chip;
                }
            }
            let trailing_space =
                ui.available_size_before_wrap().x - 174.0 - ui.spacing().item_spacing.x;
            if trailing_space > 0.0 {
                ui.add_space(trailing_space);
            }
            ui.allocate_ui_with_layout(
                Vec2::new(174.0, 26.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(RichText::new("Group by").color(MUTED));
                    select(ui, "logs-group", &mut self.filters.group, &GROUPS, 106.0);
                },
            );
        });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Filters").strong().size(14.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .link(RichText::new("Reset all").color(BLUE_TEXT))
                    .clicked()
                {
                    self.reset_filters();
                }
            });
        });
        ui.add_space(14.0);
        filter_heading(ui, "SERVER");
        if self.server_names.is_empty() {
            ui.label(RichText::new("No servers yet").small().color(MUTED));
        }
        egui::ScrollArea::vertical()
            .id_salt("logs-server-facets")
            .max_height(150.0)
            .show_rows(ui, 20.0, self.server_names.len(), |ui, indices| {
                for index in indices {
                    let name = &self.server_names[index];
                    let count = self.results.servers.get(name).copied().unwrap_or(0);
                    let mut checked = !self.filters.servers.contains(name);
                    ui.horizontal(|ui| {
                        if logs_checkbox(ui, &mut checked, name).changed() {
                            if checked {
                                self.filters.servers.remove(name);
                            } else {
                                self.filters.servers.insert(name.clone());
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(count.to_string()).small().color(MUTED));
                        });
                    });
                }
            });
        ui.add_space(13.0);
        filter_heading(ui, "SOURCE");
        for source in Source::ALL {
            filter_checkbox(
                ui,
                &mut self.filters.sources,
                source,
                source.label(),
                self.results.sources.get(&source).copied().unwrap_or(0),
            );
        }
        ui.add_space(13.0);
        filter_heading(ui, "COMMAND STATUS");
        for (status, label) in STATUSES {
            filter_checkbox(
                ui,
                &mut self.filters.statuses,
                status,
                label,
                self.results.statuses.get(&status).copied().unwrap_or(0),
            );
        }
        ui.add_space(13.0);
        filter_heading(ui, "SORT BY");
        for (sort, label) in SORTS {
            ui.radio_value(&mut self.filters.sort, sort, label);
        }
        ui.horizontal(|ui| {
            if control(ui, "Newest", !self.filters.oldest, [0.0, 30.0]).clicked() {
                self.filters.oldest = false;
            }
            if control(ui, "Oldest", self.filters.oldest, [0.0, 30.0]).clicked() {
                self.filters.oldest = true;
            }
        });
    }

    fn reset_filters(&mut self) {
        self.filters = Filters::default();
        self.draft.clear();
        self.edited = None;
    }

    fn list(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        if width != self.wrap_metrics.0 || self.timestamps != self.wrap_metrics.1 {
            let font = FontId::new(10.5, mono_family());
            let (advance, height) =
                ui.fonts(|fonts| (fonts.glyph_width(&font, '0'), fonts.row_height(&font)));
            self.wrap_metrics = (width, self.timestamps, advance.max(1.0), height.max(1.0));
            ui.ctx().request_repaint();
        }
        ui.set_min_width(width);
        ui.allocate_ui_with_layout(
            Vec2::new(width, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_space(if width < COMPACT_LIST_WIDTH {
                    10.0
                } else {
                    18.0
                });
                columns(ui, width, self.timestamps, |ui, column| {
                    ui.label(
                        RichText::new(column.to_uppercase())
                            .small()
                            .strong()
                            .color(MUTED),
                    );
                });
            },
        );
        if self.rows.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    if self.loading.is_some() || self.applied.is_none() && self.task.is_some() {
                        ui.label(
                            RichText::new(format!("Loading logs for {}…", self.caption))
                                .color(MUTED),
                        );
                    } else if self.results.total == 0 {
                        ui.label(
                            RichText::new(format!(
                                "No logs for {} in this time range.",
                                self.caption
                            ))
                            .color(MUTED),
                        );
                    } else {
                        ui.label(RichText::new("No logs match your filters").color(MUTED));
                        if ui.button("Reset filters").clicked() {
                            self.reset_filters();
                        }
                    }
                });
            });
            return;
        }
        let mut toggle = None;
        let newest_from_top = !self.filters.oldest
            && self.filters.sort == Sort::Time
            && self.filters.group == Group::None;
        let list_rect = ui.available_rect_before_wrap();
        if self.auto_scroll
            && ui.input(|input| {
                input.raw_scroll_delta.y != 0.0
                    && input
                        .pointer
                        .hover_pos()
                        .is_some_and(|pos| list_rect.contains(pos))
            })
        {
            self.auto_scroll = false;
        }
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("launcher-log-list", self.scroll_generation))
            .auto_shrink([false, false])
            .stick_to_bottom(self.auto_scroll && !newest_from_top);
        if self.auto_scroll && !self.paused && newest_from_top && self.new_logs {
            area = area.vertical_scroll_offset(0.0);
        }
        self.new_logs = false;
        ui.spacing_mut().item_spacing.y = 0.0;
        let total_height = *self.row_positions.last().unwrap_or(&0.0);
        area.show_viewport(ui, |ui, viewport| {
            ui.set_min_height(total_height);
            let start = self
                .row_positions
                .partition_point(|top| *top <= viewport.min.y)
                .saturating_sub(1);
            let end = self
                .row_positions
                .partition_point(|top| *top < viewport.max.y)
                .min(self.rows.len());
            let area = ui.available_rect_before_wrap();
            for row in start..end {
                let top = area.top() + self.row_positions[row];
                let row_height = self.row_positions[row + 1] - self.row_positions[row];
                let rect = egui::Rect::from_min_size(
                    egui::pos2(area.left(), top),
                    Vec2::new(area.width(), row_height),
                );
                let mut row_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("log-row", row))
                        .max_rect(rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                match self.rows[row] {
                    Row::Group(index) => {
                        row_ui.add_space(18.0);
                        let label = group_label(
                            &self.results.entries[index],
                            self.applied
                                .as_ref()
                                .map_or(Group::None, |filters| filters.group),
                        );
                        row_ui
                            .add(
                                egui::Label::new(RichText::new(&label).strong().color(ACCENT))
                                    .truncate(),
                            )
                            .on_hover_text(label);
                    }
                    Row::Entry(index) => {
                        if let Some(run) = self.entry_row(&mut row_ui, index, row_height) {
                            toggle = Some(run);
                        }
                    }
                    Row::Command(index) => self.expanded_command(&mut row_ui, index),
                    Row::OutputHeader(run) => self.output_header(&mut row_ui, run),
                    Row::OutputLine(run, index) => self.output_line(&mut row_ui, run, index),
                }
            }
        });
        if let Some(run) = toggle {
            if !self.expanded.remove(&run) {
                self.expanded.insert(run);
            }
            ui.ctx().request_repaint();
        }
    }

    fn entry_row(&mut self, ui: &mut Ui, index: usize, height: f32) -> Option<u64> {
        let entry = &self.results.entries[index];
        let mut toggle = None;
        let mut selected = false;
        let rect =
            egui::Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), height));
        let expanded = entry
            .command
            .as_ref()
            .is_some_and(|run| self.expanded.contains(&run.run_id));
        if self.selected == Some(entry.id) || expanded {
            ui.painter().rect_filled(rect, 0.0, RAISED);
        }
        let width = self.wrap_metrics.0;
        let compact = width < COMPACT_LIST_WIDTH;
        let rect = rect.shrink2(Vec2::new(if compact { 10.0 } else { 18.0 }, 0.0));
        ui.push_id(entry.id, |ui| {
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(rect));
                ui.set_max_width(rect.width());
                columns(ui, width, self.timestamps, |ui, column| match column {
                    "Time" => {
                        ui.label(mono(local_time(entry.ts)).color(MUTED));
                    }
                    "Level" => {
                        let (label, color, background) = entry_badge(entry);
                        badge(ui, label, color, background, false);
                    }
                    "Server" => {
                        ui.add(egui::Label::new(mono(server_name(entry)).color(MUTED)).truncate())
                            .on_hover_text(server_name(entry));
                    }
                    _ => {
                        if let Some(run) = &entry.command {
                            let icon = if expanded {
                                lucide::CHEVRON_DOWN
                            } else {
                                lucide::CHEVRON_RIGHT
                            };
                            let name = if expanded {
                                "Collapse command"
                            } else {
                                "Expand command and output"
                            };
                            if icon_button(ui, icon, name, Some(expanded), [22.0, 22.0]).clicked() {
                                toggle = Some(run.run_id);
                                selected = true;
                            }
                        }
                        let (text, long) = limited(&entry.message);
                        let command_text;
                        let preview = if entry.command.is_some() {
                            command_text = format!("$ {text}");
                            &command_text
                        } else {
                            text
                        };
                        let status = entry.command.as_ref().map(status_text);
                        let status_width = if compact { 69.0 } else { 110.0 };
                        let more_width = if compact { 30.0 } else { 73.0 };
                        let reserved = if status.is_some() { status_width } else { 0.0 }
                            + if long { more_width } else { 0.0 };
                        let width = (ui.available_width() - reserved).max(16.0);
                        let color = if entry.command.is_some() {
                            BLUE_TEXT
                        } else {
                            TEXT
                        };
                        let response = ui.add(
                            egui::Label::new(log_line(preview, color, width, self.wrap))
                                .sense(egui::Sense::click()),
                        );
                        if let Some(run) = &entry.command {
                            if response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_ui(|ui| {
                                    log_preview(
                                        ui,
                                        text,
                                        BLUE_TEXT,
                                        Some("Click to expand command and output"),
                                    )
                                })
                                .clicked()
                            {
                                toggle = Some(run.run_id);
                                selected = true;
                            }
                        } else if response
                            .on_hover_ui(|ui| log_preview(ui, text, TEXT, None))
                            .clicked()
                        {
                            selected = true;
                        }
                        if long {
                            let more = if compact {
                                icon_button(ui, lucide::MAXIMIZE, "Show more", None, [22.0, 22.0])
                            } else {
                                ui.small_button("Show more")
                            };
                            if more.clicked() {
                                self.detail = Some(detail_text(entry).into_owned());
                            }
                        }
                        if let Some((text, color, background)) = status {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let label = if compact {
                                        text.split_once(" · ")
                                            .map_or(text.as_str(), |(label, _)| label)
                                    } else {
                                        &text
                                    };
                                    badge(ui, label, color, background, true).on_hover_text(&text);
                                },
                            );
                        }
                    }
                });
            });
        });
        if selected {
            self.selected = Some(entry.id);
        }
        toggle
    }

    fn expanded_command(&mut self, ui: &mut Ui, index: usize) {
        let entry = &self.results.entries[index];
        let rect = self.output_rect(ui);
        ui.painter().rect_filled(rect, 8.0, BACKGROUND);
        let rect = rect.shrink2(Vec2::new(12.0, 1.0));
        ui.allocate_new_ui(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(rect));
                let command = detail_text(entry);
                let (preview, long) = limited(&command);
                if ui
                    .add(
                        egui::Label::new(log_line(preview, BLUE_TEXT, rect.width(), true))
                            .sense(egui::Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Open command details")
                    .clicked()
                {
                    self.detail = Some(command.clone().into_owned());
                }
                if long && ui.small_button("Show more").clicked() {
                    self.detail = Some(command.into_owned());
                }
            },
        );
    }

    fn output_rect(&self, ui: &Ui) -> egui::Rect {
        let mut rect = ui.available_rect_before_wrap();
        let width = rect.width();
        rect.min.x += output_indent(width, self.timestamps);
        rect.max.x -= if width < COMPACT_LIST_WIDTH {
            10.0
        } else {
            18.0
        };
        rect
    }

    fn output_header(&mut self, ui: &mut Ui, run: u64) {
        let mut rect = self.output_rect(ui);
        rect.min.y += 4.0;
        let count = self.results.output.get(&run).map_or(0, Vec::len);
        ui.painter().rect_filled(
            rect,
            egui::Rounding {
                nw: 10.0,
                ne: 10.0,
                ..if count == 0 {
                    egui::Rounding::same(10.0)
                } else {
                    egui::Rounding::ZERO
                }
            },
            BACKGROUND,
        );
        ui.allocate_new_ui(
            egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(12.0, 0.0))),
            |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .link(RichText::new("Copy output").color(MUTED).size(11.0))
                        .clicked()
                    {
                        self.copy(ui.ctx(), None, Some(run));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let label = format!("Output · {count} lines · stdout + stderr");
                        ui.add(
                            egui::Label::new(RichText::new(&label).color(MUTED).size(11.0))
                                .truncate(),
                        )
                        .on_hover_text(label);
                    });
                });
            },
        );
    }

    fn output_line(&mut self, ui: &mut Ui, run: u64, index: usize) {
        let Some(entries) = self.results.output.get(&run) else {
            return;
        };
        let Some(entry) = entries.get(index) else {
            return;
        };
        let line = entry.output.as_ref().and_then(|output| output.first());
        let text = line.map_or(entry.message.as_str(), |line| line.text.as_str());
        let stderr = line.is_some_and(|line| line.stream == Stream::Stderr);
        let color = if stderr || entry.level == Level::Error {
            RED
        } else if entry.level == Level::Warn {
            AMBER
        } else if text.to_ascii_lowercase().contains("success") {
            GREEN
        } else {
            TEXT
        };
        let rect = self.output_rect(ui);
        let rounding = if index + 1 == entries.len() {
            egui::Rounding {
                sw: 10.0,
                se: 10.0,
                ..egui::Rounding::ZERO
            }
        } else {
            egui::Rounding::ZERO
        };
        ui.painter().rect_filled(rect, rounding, BACKGROUND);
        let rect = rect.shrink2(Vec2::new(12.0, 0.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            ui.label(mono(format!("{:>3}", index + 1)).color(MUTED));
            let (preview, long) = limited(text);
            if (long) && ui.small_button("Show more").clicked() {
                self.detail = Some(text.to_owned());
            }
            ui.label(log_line(preview, color, ui.available_width(), self.wrap));
        });
        // Give the visible row a stable hit area even when its text is clipped.
        let response = ui.interact(rect, ui.id().with("output-preview"), egui::Sense::hover());
        response.on_hover_ui_at_pointer(|ui| log_preview(ui, text, color, None));
    }

    fn copy(&mut self, ctx: &Context, entry: Option<Arc<Entry>>, run: Option<u64>) {
        if self.copy_task.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.copy_task = Some(receiver);
        let results = self.results.clone();
        let ctx = ctx.clone();
        launcher_core::runtime_work::spawn(move || {
            let mut text = entry
                .as_ref()
                .map_or_else(String::new, |entry| entry.message.clone());
            if let Some(lines) = run.and_then(|run| results.output.get(&run)) {
                for line in lines {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&line.message);
                }
            }
            let _ = sender.send(text);
            ctx.request_repaint_of(viewport_id());
        });
    }

    fn footer(&mut self, ui: &mut Ui) {
        if let Some(notice) = &self.notice {
            ui.add(egui::Label::new(RichText::new(notice).color(MUTED)).truncate())
                .on_hover_text(notice);
        }
        let filters_ready = self.loading.is_none()
            && self.history_error.is_none()
            && self.applied.as_ref() == Some(&self.filters)
            && self.edited.is_none()
            && self.error.is_none();
        let summary = RichText::new(if self.loading.is_some() {
            "Loading saved logs…".to_owned()
        } else {
            format!(
                "Showing {} of {} entries · {} filters active",
                self.results.entries.len(),
                self.results.total,
                self.filters.active()
            )
        })
        .color(MUTED);
        if ui.available_width() >= 960.0 {
            ui.horizontal(|ui| {
                ui.label(summary);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(590.0, 30.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            self.footer_toggles(ui);
                            self.footer_actions(ui, filters_ready);
                        },
                    );
                });
            });
        } else {
            ui.label(summary);
            ui.horizontal_wrapped(|ui| {
                self.footer_toggles(ui);
                if ui.available_size_before_wrap().x < 330.0 {
                    ui.end_row();
                }
                self.footer_actions(ui, filters_ready);
            });
        }
    }

    fn footer_toggles(&mut self, ui: &mut Ui) {
        logs_checkbox(ui, &mut self.auto_scroll, "Auto-scroll");
        logs_checkbox(ui, &mut self.wrap, "Wrap lines");
        logs_checkbox(ui, &mut self.timestamps, "Timestamps");
    }

    fn footer_actions(&mut self, ui: &mut Ui, filters_ready: bool) {
        let selected = self
            .selected
            .and_then(|id| self.results.indices_by_id.get(&id))
            .and_then(|&index| self.results.entries.get(index));
        if ui
            .add_enabled(
                filters_ready && selected.is_some(),
                regular_button("Copy", [0.0, 30.0]),
            )
            .clicked()
        {
            if let Some(entry) = selected.cloned() {
                let run = entry.command.as_ref().map(|command| command.run_id);
                self.copy(ui.ctx(), Some(entry), run);
            }
        }
        for (format, label) in [("log", "Export .log"), ("json", ".json"), ("csv", ".csv")] {
            if ui
                .add_enabled(
                    filters_ready && self.export_task.is_none(),
                    regular_button(label, [0.0, 30.0]),
                )
                .clicked()
            {
                let results = self.results.clone();
                let (sender, receiver) = mpsc::channel();
                self.export_task = Some(receiver);
                let ctx = ui.ctx().clone();
                launcher_core::runtime_work::spawn(move || {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name(format!("launcher-logs.{format}"))
                        .add_filter(format, &[format])
                        .save_file()
                    {
                        let notice = match export(&path, format, &results.entries) {
                            Ok(()) => "Logs exported.".into(),
                            Err(error) => format!("Could not export logs: {error}"),
                        };
                        let _ = sender.send(notice);
                    }
                    ctx.request_repaint_of(viewport_id());
                });
            }
        }
        if ui
            .add(danger_button("Clear logs").min_size([0.0, 30.0].into()))
            .clicked()
        {
            self.confirm_clear = true;
        }
    }
}

fn group_label(entry: &Entry, group: Group) -> String {
    match group {
        Group::None => String::new(),
        Group::Server => server_name(entry).to_owned(),
        Group::Command => run_id(entry).map_or_else(
            || "Launcher events".into(),
            |id| format!("Command run {id}"),
        ),
        Group::Level => entry.level.label().to_owned(),
    }
}

fn log_columns(width: f32, timestamps: bool) -> [(&'static str, f32); 3] {
    let compact = width < COMPACT_LIST_WIDTH;
    [
        (
            "Time",
            if !timestamps {
                0.0
            } else if compact {
                78.0
            } else {
                96.0
            },
        ),
        ("Level", if compact { 52.0 } else { 66.0 }),
        ("Server", if compact { 69.0 } else { 100.0 }),
    ]
}

fn output_indent(width: f32, timestamps: bool) -> f32 {
    if width < COMPACT_LIST_WIDTH {
        10.0
    } else if timestamps {
        272.0
    } else {
        170.0
    }
}

fn columns(ui: &mut Ui, width: f32, timestamps: bool, mut cell: impl FnMut(&mut Ui, &str)) {
    let height = ui.available_height();
    for (name, width) in log_columns(width, timestamps) {
        if width > 0.0 {
            ui.allocate_ui_with_layout(
                Vec2::new(width, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(width);
                    cell(ui, name);
                },
            );
        }
    }
    cell(ui, "Message");
}

fn resize_viewport(ctx: &Context) {
    use egui::{CursorIcon as Cursor, ResizeDirection as Direction};
    let screen = ctx.screen_rect();
    if let Some(cursor) = ctx.pointer_hover_pos() {
        const EDGE: f32 = 5.0;
        let horizontal = if cursor.x - screen.left() <= EDGE {
            -1
        } else if screen.right() - cursor.x <= EDGE {
            1
        } else {
            0
        };
        let vertical = if cursor.y - screen.top() <= EDGE {
            -1
        } else if screen.bottom() - cursor.y <= EDGE {
            1
        } else {
            0
        };
        let (direction, icon) = match (horizontal, vertical) {
            (-1, -1) => (Direction::NorthWest, Cursor::ResizeNwSe),
            (1, -1) => (Direction::NorthEast, Cursor::ResizeNeSw),
            (-1, 1) => (Direction::SouthWest, Cursor::ResizeNeSw),
            (1, 1) => (Direction::SouthEast, Cursor::ResizeNwSe),
            (0, -1) => (Direction::North, Cursor::ResizeVertical),
            (0, 1) => (Direction::South, Cursor::ResizeVertical),
            (-1, 0) => (Direction::West, Cursor::ResizeHorizontal),
            (1, 0) => (Direction::East, Cursor::ResizeHorizontal),
            _ => return,
        };
        ctx.set_cursor_icon(icon);
        if ctx.input(|input| input.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
        }
    }
}

fn panel_frame(color: Color32) -> egui::Frame {
    egui::Frame::none()
        .fill(color)
        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
}

fn card(color: Color32) -> egui::Frame {
    panel_frame(color).rounding(egui::Rounding::same(12.0))
}

fn ui_family() -> FontFamily {
    FontFamily::Name("Logs UI".into())
}

fn mono_family() -> FontFamily {
    FontFamily::Name("Logs Mono".into())
}

fn mono(text: impl Into<String>) -> RichText {
    RichText::new(text).font(FontId::new(10.5, mono_family()))
}

fn detail_text(entry: &Entry) -> Cow<'_, str> {
    let Some(command) = entry
        .command
        .as_ref()
        .filter(|run| run.args.iter().any(|arg| arg.contains('\n')))
    else {
        return Cow::Borrowed(&entry.message);
    };
    let mut detail = command.cmd.clone();
    for arg in &command.args {
        detail.push(' ');
        if arg.contains('\n') {
            detail.push_str(&crate::remote::shell_quote(arg));
        } else if arg.is_empty() || arg.chars().any(char::is_whitespace) {
            detail.push_str(&format!("{arg:?}"));
        } else {
            detail.push_str(arg);
        }
    }
    Cow::Owned(detail)
}

fn log_preview(ui: &mut Ui, text: &str, color: Color32, hint: Option<&str>) {
    ui.set_max_width(360.0);
    let shorter = text
        .char_indices()
        .nth(320)
        .map(|(end, _)| format!("{}…", &text[..end]));
    let mut preview = log_line(shorter.as_deref().unwrap_or(text), color, 360.0, true);
    preview.wrap.max_rows = 5;
    ui.label(preview);
    if let Some(hint) = hint {
        ui.label(RichText::new(hint).size(10.0).color(MUTED));
    }
}

fn log_line(text: &str, color: Color32, width: f32, wrap: bool) -> egui::text::LayoutJob {
    // A single visible line never needs shaping thousands of off-screen glyphs.
    let display = if !wrap {
        let visible = (width / 3.0).clamp(0.0, LINE_LIMIT as f32) as usize + 8;
        match text.char_indices().nth(visible) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text.to_owned(),
        }
    } else {
        text.to_owned()
    };
    let mut job =
        egui::text::LayoutJob::simple(display, FontId::new(10.0, mono_family()), color, width);
    job.wrap.max_rows = if wrap { usize::MAX } else { 1 };
    job.wrap.break_anywhere = true;
    job
}

fn style(ui: &mut Ui) {
    let style = ui.style_mut();
    style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    style.spacing.interact_size.y = 22.0;
    style.spacing.button_padding = Vec2::new(8.0, 3.0);
    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::new(11.5, ui_family()));
    style
        .text_styles
        .insert(egui::TextStyle::Button, FontId::new(11.0, ui_family()));
    style
        .text_styles
        .insert(egui::TextStyle::Small, FontId::new(11.0, ui_family()));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, FontId::new(10.5, mono_family()));
    let visuals = &mut style.visuals;
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = PANEL;
    visuals.extreme_bg_color = PANEL;
    visuals.clip_rect_margin = 0.0;
    visuals.window_fill = PANEL;
    visuals.window_stroke = egui::Stroke::NONE;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::NONE;
    visuals.widgets.noninteractive.weak_bg_fill = BACKGROUND;
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, Color32::WHITE);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_fill = RAISED;
        widget.weak_bg_fill = RAISED;
        widget.bg_stroke = egui::Stroke::NONE;
        widget.rounding = egui::Rounding::same(10.0);
    }
    visuals.widgets.active.bg_stroke = egui::Stroke::new(2.0_f32, ACCENT);
    visuals.widgets.inactive.bg_fill = PANEL;
    visuals.widgets.inactive.weak_bg_fill = PANEL;
}

fn icon_button(
    ui: &mut Ui,
    icon: &str,
    name: &str,
    expanded: Option<bool>,
    size: [f32; 2],
) -> egui::Response {
    let response = ui.add(
        egui::Button::new(
            RichText::new(icon)
                .color(TEXT)
                .family(FontFamily::Proportional),
        )
        .min_size(size.into())
        .fill(RAISED)
        .rounding(egui::Rounding::same(7.0)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    if let Some(expanded) = expanded {
        let _ = ui
            .ctx()
            .accesskit_node_builder(response.id, |node| node.set_expanded(expanded));
    }
    response.on_hover_text(name)
}

fn regular_button(label: &str, size: [f32; 2]) -> egui::Button<'_> {
    egui::Button::new(label)
        .fill(PANEL)
        .rounding(egui::Rounding::same(10.0))
        .min_size(size.into())
}

fn control(ui: &mut Ui, label: &str, selected: bool, size: [f32; 2]) -> egui::Response {
    let text = RichText::new(label).color(if selected { Color32::WHITE } else { TEXT });
    ui.add(
        egui::Button::new(text)
            .fill(if selected { ACCENT } else { PANEL })
            .rounding(egui::Rounding::same(10.0))
            .min_size(size.into()),
    )
}

fn badge(ui: &mut Ui, label: &str, color: Color32, fill: Color32, pill: bool) -> egui::Response {
    let font = FontId::new(if pill { 11.0 } else { 10.0 }, ui_family());
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let height = if pill { 19.0 } else { 17.0 };
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(text.size().x + if pill { 18.0 } else { 14.0 }, height),
        egui::Sense::hover(),
    );
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, if pill { 10.0 } else { 5.0 }, fill);
        ui.painter()
            .galley(rect.center() - text.size() * 0.5, text, color);
    }
    response
}

fn danger_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(RED))
        .fill(DANGER)
        .rounding(egui::Rounding::same(10.0))
}

fn filter_heading(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).strong().color(MUTED));
}

fn logs_checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> egui::Response {
    ui.scope(|ui| {
        let style = ui.style_mut();
        style.spacing.icon_width = 13.0;
        style.spacing.icon_width_inner = 9.0;
        let fill = if *checked { ACCENT } else { RAISED };
        for widget in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            widget.bg_fill = fill;
            widget.rounding = egui::Rounding::same(3.0);
            widget.expansion = 0.0;
            widget.fg_stroke.color = Color32::WHITE;
        }
        ui.checkbox(checked, label)
    })
    .inner
}

fn filter_checkbox<T: Ord>(
    ui: &mut Ui,
    excluded: &mut BTreeSet<T>,
    key: T,
    label: &str,
    count: usize,
) {
    ui.horizontal(|ui| {
        let mut enabled = !excluded.contains(&key);
        let label_width = (ui.available_width() - 36.0).max(0.0);
        let changed = ui
            .allocate_ui_with_layout(
                Vec2::new(label_width, 0.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(label_width);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    logs_checkbox(ui, &mut enabled, label)
                        .on_hover_text(label)
                        .changed()
                },
            )
            .inner;
        if changed {
            if enabled {
                excluded.remove(&key);
            } else {
                excluded.insert(key);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(count.to_string()).small().color(MUTED));
        });
    });
}

fn select<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    current: &mut T,
    options: &[(T, &str)],
    width: f32,
) {
    let selected = options
        .iter()
        .find_map(|(value, label)| (*current == *value).then_some(*label))
        .unwrap_or_default();
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = if id == "logs-range" { 28.0 } else { 25.0 };
        egui::ComboBox::from_id_salt(id)
            .width(width)
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for (value, label) in options {
                    ui.selectable_value(current, *value, *label);
                }
            });
    });
}

fn limited(text: &str) -> (&str, bool) {
    if text.len() <= LINE_LIMIT {
        return (text, false);
    }
    text.char_indices()
        .nth(LINE_LIMIT)
        .map_or((text, false), |(index, _)| (&text[..index], true))
}

fn local_time(ts: DateTime<Utc>) -> String {
    ts.with_timezone(&Local).format("%H:%M:%S%.3f").to_string()
}

fn entry_badge(entry: &Entry) -> (&str, Color32, Color32) {
    let info = Color32::from_rgb(27, 51, 84);
    let error = Color32::from_rgb(74, 26, 29);
    match (entry.kind, entry.level) {
        (Kind::Command, Level::Error) | (_, Level::Error) => ("ERROR", RED, error),
        (Kind::Command, _) => ("CMD", CMD_TEXT, Color32::from_rgb(46, 33, 80)),
        (Kind::Output, _) => ("OUT", MUTED, RAISED),
        (_, Level::Debug) => ("DEBUG", MUTED, RAISED),
        (_, Level::Info) => ("INFO", BLUE_TEXT, info),
        (_, Level::Warn) => ("WARN", AMBER, Color32::from_rgb(58, 44, 11)),
    }
}

fn status_text(run: &launcher_logs::CommandRun) -> (String, Color32, Color32) {
    let elapsed = run.duration_ms.map_or_else(
        || (Utc::now() - run.started_at).num_milliseconds().max(0) as u64,
        |duration| duration,
    );
    let duration = if elapsed >= 10_000 {
        format!("{}s", elapsed / 1000)
    } else {
        format!("{:.1}s", elapsed as f64 / 1000.0)
    };
    match run.status {
        Status::Running => (
            format!("Running · {duration}"),
            BLUE_TEXT,
            Color32::from_rgb(27, 51, 84),
        ),
        Status::Success => (
            format!("Exit {} · {duration}", run.exit_code.unwrap_or(0)),
            GREEN,
            Color32::from_rgb(18, 53, 31),
        ),
        Status::Failed => (
            format!(
                "{} · {duration}",
                run.exit_code
                    .map_or_else(|| "Failed".into(), |code| format!("Exit {code}"))
            ),
            RED,
            Color32::from_rgb(74, 26, 29),
        ),
        Status::Killed => (
            format!("Killed · {duration}"),
            AMBER,
            Color32::from_rgb(58, 44, 11),
        ),
    }
}

fn export(path: &std::path::Path, format: &str, entries: &[Arc<Entry>]) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    let mut file = BufWriter::new(temp.as_file_mut());
    match format {
        "json" => {
            let mut serializer = serde_json::Serializer::pretty(&mut file);
            serde::Serializer::collect_seq(&mut serializer, entries.iter().map(AsRef::as_ref))?;
        }
        "csv" => {
            writeln!(file, "time,level,source,server,type,run_id,message")?;
            for entry in entries {
                for (index, field) in [
                    entry.ts.to_rfc3339(),
                    entry.level.label().to_owned(),
                    entry.source.label().to_owned(),
                    server_name(entry).to_owned(),
                    format!("{:?}", entry.kind).to_lowercase(),
                    run_id(entry).map_or_else(String::new, |id| id.to_string()),
                    entry.message.clone(),
                ]
                .into_iter()
                .enumerate()
                {
                    if index > 0 {
                        write!(file, ",")?;
                    }
                    let prefix = if field.starts_with(['=', '+', '-', '@', '\t', '\r']) {
                        "'"
                    } else {
                        ""
                    };
                    write!(file, "\"{}{}\"", prefix, field.replace('"', "\"\""))?;
                }
                writeln!(file)?;
            }
        }
        _ => {
            for entry in entries {
                writeln!(
                    file,
                    "{} [{}] [{}] {}",
                    entry.ts.to_rfc3339(),
                    entry.level.label(),
                    server_name(entry),
                    entry.message
                )?;
            }
        }
    }
    file.flush()?;
    drop(file);
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, server: &str, level: Level, message: &str) -> Arc<Entry> {
        Arc::new(Entry {
            id,
            ts: Utc::now(),
            level,
            source: Source::Launcher,
            server: Some(server.into()),
            kind: Kind::Log,
            message: message.into(),
            command: None,
            output: None,
            run_id: None,
            machine: None,
        })
    }

    #[test]
    fn switching_machines_discards_old_rows_and_selection_before_loading() {
        let mut window = LogsWindow::default();
        {
            let mut state = window.state.lock().unwrap();
            let filters = Filters {
                range: Range::Recent,
                ..Default::default()
            };
            state.open = true;
            state.results = Arc::new(
                filter_entries(&[entry(1, "Private", Level::Info, "old")], &filters).unwrap(),
            );
            state.selected = Some(1);
            state.rows.push(Row::Entry(0));
        }
        let machine = Machine::Remote("remote-a".into());
        window.open(
            &Context::default(),
            machine.clone(),
            "Remote A".into(),
            ["API".into()],
        );
        let state = window.state.lock().unwrap();
        assert!(state.machine == machine);
        assert_eq!(state.caption, "Remote A");
        assert_eq!(state.server_names, ["API"]);
        assert!(
            state.selected.is_none() && state.rows.is_empty() && state.results.entries.is_empty()
        );
    }

    #[test]
    fn text_server_and_level_filters_combine_and_sort() {
        let entries = [
            entry(1, "API", Level::Warn, "Request timed out"),
            entry(2, "API", Level::Info, "request accepted"),
            entry(3, "Worker", Level::Warn, "request cancelled"),
            entry(4, "API", Level::Warn, "unrelated"),
            entry(5, "API", Level::Warn, "request expired"),
        ];
        let mut filters = Filters {
            query: "REQUEST".into(),
            servers: BTreeSet::from(["Worker".into()]),
            chip: Chip::Level(Level::Warn),
            range: Range::Recent,
            ..Default::default()
        };
        let results = filter_entries(&entries, &filters).unwrap();
        assert_eq!(
            results
                .entries
                .iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            [5, 1]
        );
        assert_eq!(results.levels[0], 3);
        filters.oldest = true;
        let results = filter_entries(&entries, &filters).unwrap();
        assert_eq!(
            results
                .entries
                .iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            [1, 5]
        );
    }

    #[test]
    fn expanded_commands_have_a_wrapped_row_before_their_output() {
        let mut command = (*entry(1, "API", Level::Info, &"arg ".repeat(150))).clone();
        command.kind = Kind::Command;
        command.command = Some(launcher_logs::CommandRun {
            run_id: 1,
            cmd: "command".into(),
            args: Vec::new(),
            cwd: String::new(),
            pid: None,
            started_at: command.ts,
            ended_at: None,
            duration_ms: None,
            exit_code: None,
            status: Status::Running,
        });
        let mut line = (*entry(2, "API", Level::Info, "output")).clone();
        line.kind = Kind::Output;
        let results = Results {
            entries: vec![Arc::new(command)],
            output: HashMap::from([(1, vec![Arc::new(line)])]),
            ..Default::default()
        };
        let expanded = BTreeSet::from([1]);
        let rows = build_rows(&results, Group::None, &expanded);
        assert!(matches!(
            &rows[..],
            [
                Row::Entry(0),
                Row::Command(0),
                Row::OutputHeader(1),
                Row::OutputLine(1, 0)
            ]
        ));
        let layout = LayoutKey {
            expanded,
            wrap: false,
            metrics: (680.0, true, 7.5, 16.0),
        };
        let positions = size_rows(&rows, &results, &layout);
        assert!(positions[2] - positions[1] > ROW_HEIGHT);
    }

    #[test]
    fn exclusions_do_not_hide_unrelated_or_unassigned_events() {
        let mut unassigned = (*entry(2, "", Level::Info, "launcher event")).clone();
        unassigned.server = None;
        let all = [
            entry(1, "API", Level::Info, "server event"),
            Arc::new(unassigned),
        ];
        let mut filters = Filters {
            range: Range::Recent,
            servers: BTreeSet::from(["API".into()]),
            ..Default::default()
        };
        for statuses in [BTreeSet::new(), BTreeSet::from([Status::Failed])] {
            filters.statuses = statuses;
            let results = filter_entries(&all, &filters).unwrap();
            assert_eq!(results.entries.len(), 1);
            assert_eq!(results.entries[0].id, 2);
            assert_eq!(results.sources[&Source::Launcher], 1);
        }
    }

    #[test]
    fn output_search_and_copy_respect_the_window_and_cross_boundary_status() {
        let now = Utc::now();
        let mut command = (*entry(1, "API", Level::Info, "build")).clone();
        command.kind = Kind::Command;
        command.ts = now - ChronoDuration::hours(2);
        command.command = Some(launcher_logs::CommandRun {
            run_id: 1,
            cmd: "build".into(),
            args: Vec::new(),
            cwd: String::new(),
            pid: None,
            started_at: command.ts,
            ended_at: Some(now),
            duration_ms: None,
            exit_code: None,
            status: Status::Killed,
        });
        let line = |id, ts, text| {
            let mut e = (*entry(id, "API", Level::Info, text)).clone();
            e.ts = ts;
            e.run_id = Some(1);
            e.kind = Kind::Output;
            Arc::new(e)
        };
        let all = [
            Arc::new(command),
            line(2, now - ChronoDuration::minutes(5), "first"),
            line(3, now, "last"),
        ];
        let mut filters = Filters {
            range: Range::Custom,
            until: (now - ChronoDuration::minutes(1)).to_rfc3339(),
            query: "first".into(),
            ..Default::default()
        };
        let results = filter_entries(&all, &filters).unwrap();
        assert_eq!(results.output[&1].len(), 1);
        assert_eq!(results.output[&1][0].id, 2);
        assert_eq!((results.total, results.entries.len()), (2, 2));
        filters.query = "last".into();
        assert!(filter_entries(&all, &filters).unwrap().entries.is_empty());
        filters.query.clear();
        filters.range = Range::Hour;
        let results = filter_entries(&all, &filters).unwrap();
        assert_eq!(results.entries.len(), 2);
        assert!(results.output.is_empty());
        filters.statuses.insert(Status::Failed);
        assert!(filter_entries(&all, &filters).unwrap().entries.is_empty());
    }

    #[test]
    fn invalid_regex_and_reversed_dates_are_reported() {
        let mut filters = Filters {
            query: "[".into(),
            regex: true,
            ..Default::default()
        };
        assert!(filter_entries(&[], &filters).is_err());
        filters.regex = false;
        filters.range = Range::Custom;
        filters.from = "2026-04-02T12:00:00Z".into();
        filters.until = "2026-04-01T12:00:00Z".into();
        assert!(filter_entries(&[], &filters).is_err());
    }

    #[test]
    fn truncation_respects_unicode_boundaries() {
        let data = "λ".repeat(10_001);
        let (shown, truncated) = limited(&data);
        assert!(truncated);
        assert_eq!(shown.chars().count(), 10_000);
    }
}

pub(crate) fn persistence_filters(ui: &mut Ui, settings: &mut launcher_logs::LogSettings) {
    ui.horizontal(|ui| {
        ui.label("Keep saved logs for");
        egui::ComboBox::from_id_salt("log_retention")
            .selected_text(if settings.retention_days == 0 {
                "Until rotated".into()
            } else {
                format!("{} days", settings.retention_days)
            })
            .show_ui(ui, |ui| {
                for days in [0, 1, 7, 14, 30, 90, 365] {
                    let caption = if days == 0 {
                        "Until rotated".into()
                    } else {
                        format!("{days} days")
                    };
                    ui.selectable_value(&mut settings.retention_days, days, caption);
                }
            });
    });
    ui.label(RichText::new("File size and count limits apply per PC.").weak());
    ui.add_space(4.0);
    ui.label("PCs to save");
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut settings.save_local, "This PC");
        ui.checkbox(&mut settings.save_remote, "Remote PCs");
    });
    ui.label("Sources to save");
    ui.horizontal_wrapped(|ui| {
        for source in Source::ALL {
            ui.checkbox(&mut settings.save_sources[source as usize], source.label());
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut settings.save_commands, "Commands");
        ui.checkbox(&mut settings.save_output, "Command output");
    });
}
