//! Vector log aggregation for the insights report.
//!
//! Input is one file per day: `YYYY-MM-DD.jsonl` or `YYYY-MM-DD.jsonl.gz`, where each
//! line is a Claude Code event. Output is a serializable [`Telemetry`] summary.

use anyhow::{Result, bail};
use chrono::{DateTime, Local, NaiveDate, Timelike};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

const TOP_PROJECTS: usize = 15;
const TOP_TOOLS: usize = 10;
const TOP_BRANCHES: usize = 8;

/// Inclusive range of local calendar days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl Window {
    /// Errors when `from` is after `to`.
    pub fn new(from: NaiveDate, to: NaiveDate) -> Result<Self> {
        if from > to {
            bail!("from {from} is after to {to}");
        }
        Ok(Self { from, to })
    }

    /// Every representable day, for when no range was given.
    pub fn all() -> Self {
        Self {
            from: NaiveDate::from_ymd_opt(1970, 1, 1).expect("1970-01-01 is a valid date"),
            to: NaiveDate::from_ymd_opt(9999, 12, 31).expect("9999-12-31 is a valid date"),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Telemetry {
    pub date_range: DateRange,
    pub files_read: Vec<String>,
    pub files_skipped: Vec<Skipped>,
    pub events: u64,
    pub assistant_events: u64,
    pub malformed_lines: u64,
    pub untimed_events: u64,
    pub tokens: Tokens,
    pub models: Vec<Ranked>,
    pub projects: Vec<Ranked>,
    pub tool_calls_total: u64,
    pub tools: Vec<Ranked>,
    pub permission_modes: Vec<Ranked>,
    pub branches: Vec<Ranked>,
    /// Event counts for local hours 0 through 23.
    pub hourly: Vec<u64>,
    pub peak_hour: usize,
    pub low_hour: usize,
}

#[derive(Debug, Serialize)]
pub struct DateRange {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Serialize)]
pub struct Skipped {
    pub file: String,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct Tokens {
    pub total: u64,
    pub input: u64,
    pub output: u64,
    pub cache_creation: u64,
    pub cache_read: u64,
    /// cache_read / (cache_read + cache_creation + input), as a percentage.
    pub cache_hit_rate_pct: f64,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Ranked {
    pub name: String,
    pub count: u64,
    pub pct: f64,
}

/// Summarize every log file in `dir` whose day falls inside `window`.
///
/// A file that cannot be opened or stops reading partway is listed in
/// `files_skipped`. Events read before the failure still count.
/// Errors only when the directory is unreadable or holds no files for the window.
pub fn analyze_dir(dir: &Path, window: Window) -> Result<Telemetry> {
    let files = list_files(dir, window)?;
    if files.is_empty() {
        bail!(
            "no vector files in {} for {}..{}",
            dir.display(),
            window.from,
            window.to
        );
    }

    let mut agg = Aggregator::new(window);
    let mut files_read = Vec::new();
    let mut files_skipped = Vec::new();
    for path in &files {
        let name = file_name(path);
        match read_file(path, &mut agg) {
            Ok(()) => files_read.push(name),
            Err(reason) => files_skipped.push(Skipped { file: name, reason }),
        }
    }
    Ok(agg.finish(files_read, files_skipped))
}

/// Daily log files in `dir` inside `window`, sorted by day.
///
/// When a day has both `.jsonl` and `.jsonl.gz`, the plain file wins.
pub fn list_files(dir: &Path, window: Window) -> Result<Vec<PathBuf>> {
    let entries =
        fs::read_dir(dir).map_err(|e| anyhow::anyhow!("cannot read {}: {e}", dir.display()))?;
    let mut by_day: BTreeMap<NaiveDate, PathBuf> = BTreeMap::new();
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let (stem, gz) = match (name.strip_suffix(".jsonl.gz"), name.strip_suffix(".jsonl")) {
            (Some(stem), _) => (stem, true),
            (None, Some(stem)) => (stem, false),
            (None, None) => continue,
        };
        let Ok(day) = NaiveDate::parse_from_str(stem, "%Y-%m-%d") else {
            continue;
        };
        if !(window.from..=window.to).contains(&day) {
            continue;
        }
        let plain_kept = by_day.get(&day).is_some_and(|existing| !is_gz(existing));
        if plain_kept {
            continue;
        }
        if gz {
            by_day.entry(day).or_insert(path);
        } else {
            by_day.insert(day, path);
        }
    }
    Ok(by_day.into_values().collect())
}

fn is_gz(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "gz")
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn open_lines(path: &Path) -> std::io::Result<Box<dyn BufRead>> {
    let file = File::open(path)?;
    if is_gz(path) {
        // MultiGzDecoder also reads files that were appended to as several gzip members.
        Ok(Box::new(BufReader::new(flate2::read::MultiGzDecoder::new(
            file,
        ))))
    } else {
        Ok(Box::new(BufReader::new(file)))
    }
}

fn read_file(path: &Path, agg: &mut Aggregator) -> std::result::Result<(), String> {
    let reader = open_lines(path).map_err(|e| format!("open failed: {e}"))?;
    for line in reader.lines() {
        let text = line.map_err(|e| format!("read stopped early: {e}"))?;
        if text.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(&text) {
            Ok(event) => agg.ingest(&event),
            Err(_) => agg.malformed_lines += 1,
        }
    }
    Ok(())
}

#[derive(Default)]
struct Totals {
    input: u64,
    output: u64,
    cache_creation: u64,
    cache_read: u64,
}

impl Totals {
    fn add_usage(&mut self, usage: &Value) {
        let field = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
        self.input += field("input_tokens");
        self.output += field("output_tokens");
        self.cache_read += field("cache_read_input_tokens");
        // Newer logs split cache creation by TTL. Older ones only have the flat total.
        self.cache_creation += match usage.get("cache_creation") {
            Some(split) if split.is_object() => {
                let ttl = |key: &str| split.get(key).and_then(Value::as_u64).unwrap_or(0);
                ttl("ephemeral_1h_input_tokens") + ttl("ephemeral_5m_input_tokens")
            }
            _ => field("cache_creation_input_tokens"),
        };
    }
}

struct Aggregator {
    window: Window,
    events: u64,
    assistant_events: u64,
    untimed_events: u64,
    malformed_lines: u64,
    totals: Totals,
    /// Streamed assistant messages repeat usage on each content block. Count each message once.
    seen_message_ids: HashSet<String>,
    /// tool_use blocks can repeat across events. Count each tool_use id once.
    seen_tool_ids: HashSet<String>,
    tool_calls: u64,
    models: HashMap<String, u64>,
    projects: HashMap<String, u64>,
    tools: HashMap<String, u64>,
    permission_modes: HashMap<String, u64>,
    branches: HashMap<String, u64>,
    hourly: [u64; 24],
}

impl Aggregator {
    fn new(window: Window) -> Self {
        Self {
            window,
            events: 0,
            assistant_events: 0,
            untimed_events: 0,
            malformed_lines: 0,
            totals: Totals::default(),
            seen_message_ids: HashSet::new(),
            seen_tool_ids: HashSet::new(),
            tool_calls: 0,
            models: HashMap::new(),
            projects: HashMap::new(),
            tools: HashMap::new(),
            permission_modes: HashMap::new(),
            branches: HashMap::new(),
            hourly: [0; 24],
        }
    }

    fn ingest(&mut self, event: &Value) {
        let Some(timestamp) = event
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        else {
            self.untimed_events += 1;
            return;
        };
        let local = timestamp.with_timezone(&Local);
        let day = local.date_naive();
        if !(self.window.from..=self.window.to).contains(&day) {
            return;
        }
        self.events += 1;
        self.hourly[local.hour() as usize] += 1;

        let project = event
            .get("cwd")
            .and_then(Value::as_str)
            .filter(|cwd| cwd.contains("/dev/"))
            .and_then(|cwd| Path::new(cwd).file_name())
            .and_then(|name| name.to_str());
        if let Some(name) = project {
            *self.projects.entry(name.to_string()).or_default() += 1;
        }
        if let Some(mode) = event.get("permissionMode").and_then(Value::as_str) {
            *self.permission_modes.entry(mode.to_string()).or_default() += 1;
        }
        if let Some(branch) = event.get("gitBranch").and_then(Value::as_str) {
            *self.branches.entry(branch.to_string()).or_default() += 1;
        }

        if event.get("type").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        self.assistant_events += 1;
        let Some(message) = event.get("message") else {
            return;
        };
        if let Some(model) = message.get("model").and_then(Value::as_str) {
            *self.models.entry(model.to_string()).or_default() += 1;
        }
        let first_sight = match message.get("id").and_then(Value::as_str) {
            Some(id) => self.seen_message_ids.insert(id.to_string()),
            None => true,
        };
        if let Some(usage) = message.get("usage").filter(|_| first_sight) {
            self.totals.add_usage(usage);
        }
        let Some(blocks) = message.get("content").and_then(Value::as_array) else {
            return;
        };
        for block in blocks {
            if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                continue;
            }
            let first_tool = match block.get("id").and_then(Value::as_str) {
                Some(id) => self.seen_tool_ids.insert(id.to_string()),
                None => true,
            };
            if first_tool {
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("(unnamed)");
                self.tool_calls += 1;
                *self.tools.entry(name.to_string()).or_default() += 1;
            }
        }
    }

    fn finish(self, files_read: Vec<String>, files_skipped: Vec<Skipped>) -> Telemetry {
        let t = &self.totals;
        let total = t.input + t.output + t.cache_creation + t.cache_read;
        let cache_denominator = t.cache_read + t.cache_creation + t.input;
        let peak_hour = (0..24).max_by_key(|&h| self.hourly[h]).unwrap_or(0);
        let low_hour = (0..24).min_by_key(|&h| self.hourly[h]).unwrap_or(0);

        Telemetry {
            date_range: DateRange {
                from: self.window.from.to_string(),
                to: self.window.to.to_string(),
            },
            files_read,
            files_skipped,
            events: self.events,
            assistant_events: self.assistant_events,
            malformed_lines: self.malformed_lines,
            untimed_events: self.untimed_events,
            tokens: Tokens {
                total,
                input: t.input,
                output: t.output,
                cache_creation: t.cache_creation,
                cache_read: t.cache_read,
                cache_hit_rate_pct: pct(t.cache_read, cache_denominator),
            },
            models: ranked(&self.models, self.assistant_events, usize::MAX),
            projects: ranked(&self.projects, self.events, TOP_PROJECTS),
            tool_calls_total: self.tool_calls,
            tools: ranked(&self.tools, self.tool_calls, TOP_TOOLS),
            permission_modes: ranked(&self.permission_modes, self.events, usize::MAX),
            branches: ranked(&self.branches, self.events, TOP_BRANCHES),
            hourly: self.hourly.to_vec(),
            peak_hour,
            low_hour,
        }
    }
}

/// `part` as a percentage of `whole`, rounded to one decimal place.
fn pct(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64 * 1000.0).round() / 10.0
    }
}

/// Largest first, ties broken by name, cut to `top` entries.
fn ranked(counts: &HashMap<String, u64>, whole: u64, top: usize) -> Vec<Ranked> {
    let mut rows: Vec<(&String, &u64)> = counts.iter().collect();
    rows.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    rows.into_iter()
        .take(top)
        .map(|(name, count)| Ranked {
            name: name.clone(),
            count: *count,
            pct: pct(*count, whole),
        })
        .collect()
}
