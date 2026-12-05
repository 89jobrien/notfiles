use chrono::NaiveDate;
use flate2::{Compression, write::GzEncoder};
use notinsights::{Window, analyze_dir, list_files};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").expect("valid test date")
}

fn window(from: &str, to: &str) -> Window {
    Window::new(day(from), day(to)).expect("valid test window")
}

fn user_event(ts: &str, cwd: &str) -> String {
    json!({
        "type": "user",
        "timestamp": ts,
        "cwd": cwd,
        "gitBranch": "main",
        "permissionMode": "default",
    })
    .to_string()
}

fn assistant_event(
    ts: &str,
    cwd: &str,
    message_id: &str,
    model: &str,
    usage: Value,
    tool: Option<(&str, &str)>,
) -> String {
    let content = match tool {
        Some((id, name)) => json!([{"type": "tool_use", "id": id, "name": name}]),
        None => json!([]),
    };
    json!({
        "type": "assistant",
        "timestamp": ts,
        "cwd": cwd,
        "gitBranch": "main",
        "permissionMode": "default",
        "message": {
            "id": message_id,
            "model": model,
            "usage": usage,
            "content": content,
        },
    })
    .to_string()
}

fn write_plain(dir: &Path, name: &str, lines: &[String]) {
    let mut body = String::new();
    for line in lines {
        body.push_str(line);
        body.push('\n');
    }
    std::fs::write(dir.join(name), body).expect("write fixture");
}

fn write_gz(dir: &Path, name: &str, lines: &[String]) {
    let file = std::fs::File::create(dir.join(name)).expect("create fixture");
    let mut encoder = GzEncoder::new(file, Compression::default());
    for line in lines {
        encoder.write_all(line.as_bytes()).expect("write fixture");
        encoder.write_all(b"\n").expect("write fixture");
    }
    encoder.finish().expect("finish gzip fixture");
}

fn approx(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() < 1e-9
}

/// Fixture with known totals. Timestamps are noon UTC, so local dates stay within
/// the test window for any timezone from UTC-12 to UTC+11.
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");

    write_plain(
        dir.path(),
        "2026-12-01.jsonl",
        &[
            user_event("2026-12-01T12:00:00Z", "/Users/x/dev/alpha"),
            assistant_event(
                "2026-12-01T12:01:00Z",
                "/Users/x/dev/alpha",
                "m1",
                "claude-a",
                json!({"input_tokens": 10, "output_tokens": 5}),
                Some(("t1", "Bash")),
            ),
            // Same message and tool id as the line above. Must not be counted twice.
            assistant_event(
                "2026-12-01T12:01:01Z",
                "/Users/x/dev/alpha",
                "m1",
                "claude-a",
                json!({"input_tokens": 10, "output_tokens": 5}),
                Some(("t1", "Bash")),
            ),
            assistant_event(
                "2026-12-01T12:02:00Z",
                "/Users/x/other",
                "m2",
                "claude-b",
                json!({
                    "input_tokens": 4,
                    "output_tokens": 50,
                    "cache_read_input_tokens": 1000,
                    "cache_creation": {
                        "ephemeral_1h_input_tokens": 100,
                        "ephemeral_5m_input_tokens": 20,
                    },
                }),
                Some(("t2", "Read")),
            ),
            "not json at all".to_string(),
            json!({"type": "user", "cwd": "/Users/x/dev/alpha"}).to_string(),
            // Outside the window, so ignored.
            user_event("2026-10-01T12:00:00Z", "/Users/x/dev/alpha"),
        ],
    );

    write_gz(
        dir.path(),
        "2026-12-02.jsonl.gz",
        &[assistant_event(
            "2026-12-02T12:00:00Z",
            "/Users/x/dev/beta",
            "m3",
            "claude-a",
            json!({"input_tokens": 1, "output_tokens": 1}),
            Some(("t3", "Bash")),
        )],
    );

    // Not gzip data, so reading fails on the first line.
    std::fs::write(
        dir.path().join("2026-12-03.jsonl.gz"),
        b"definitely not gzip",
    )
    .expect("write corrupt fixture");

    // Outside the window, so never opened.
    write_plain(
        dir.path(),
        "2026-11-01.jsonl",
        &[user_event("2026-11-01T12:00:00Z", "/Users/x/dev/gamma")],
    );

    dir
}

#[test]
fn analyze_counts_dedupes_and_skips() {
    let dir = fixture();
    let t = analyze_dir(dir.path(), window("2026-11-30", "2026-12-04")).expect("analyze");

    assert_eq!(
        t.files_read,
        vec!["2026-12-01.jsonl", "2026-12-02.jsonl.gz"]
    );
    assert_eq!(t.files_skipped.len(), 1);
    assert_eq!(t.files_skipped[0].file, "2026-12-03.jsonl.gz");

    // user, m1, m1 duplicate, m2 from day one, and m3 from day two.
    assert_eq!(t.events, 5);
    assert_eq!(t.assistant_events, 4);
    assert_eq!(t.malformed_lines, 1);
    assert_eq!(t.untimed_events, 1);

    // m1 once, m2 once, m3 once. The duplicate adds nothing.
    assert_eq!(t.tokens.input, 15);
    assert_eq!(t.tokens.output, 56);
    assert_eq!(t.tokens.cache_read, 1000);
    assert_eq!(t.tokens.cache_creation, 120);
    assert_eq!(t.tokens.total, 1191);
    // 1000 / (1000 + 120 + 15) = 88.1%
    assert!(approx(t.tokens.cache_hit_rate_pct, 88.1));

    // t1 once, t2, t3. The duplicate t1 is not counted.
    assert_eq!(t.tool_calls_total, 3);
    assert_eq!(t.tools[0].name, "Bash");
    assert_eq!(t.tools[0].count, 2);
    assert!(approx(t.tools[0].pct, 66.7));
    assert_eq!(t.tools[1].name, "Read");
    assert_eq!(t.tools[1].count, 1);

    // claude-a appears on m1, its duplicate, and m3. That is 3 of 4 assistant events.
    assert_eq!(t.models[0].name, "claude-a");
    assert_eq!(t.models[0].count, 3);
    assert!(approx(t.models[0].pct, 75.0));

    // alpha has three events. beta has one. The /Users/x/other event is not a project.
    assert_eq!(t.projects[0].name, "alpha");
    assert_eq!(t.projects[0].count, 3);
    assert_eq!(t.projects[1].name, "beta");
    assert_eq!(t.projects[1].count, 1);

    assert_eq!(t.branches[0].name, "main");

    assert_eq!(t.hourly.len(), 24);
    assert_eq!(t.hourly.iter().sum::<u64>(), t.events);
    assert!(t.peak_hour < 24 && t.low_hour < 24);
}

#[test]
fn analyze_errors_when_no_files_in_window() {
    let dir = fixture();
    let result = analyze_dir(dir.path(), window("2025-01-01", "2025-01-02"));
    assert!(result.is_err());
}

#[test]
fn analyze_errors_when_directory_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("no-such-dir");
    assert!(analyze_dir(&missing, Window::all()).is_err());
}

#[test]
fn list_files_prefers_plain_over_gzip_for_same_day() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_plain(
        dir.path(),
        "2026-12-04.jsonl",
        &[user_event("2026-12-04T12:00:00Z", "/x")],
    );
    write_gz(
        dir.path(),
        "2026-12-04.jsonl.gz",
        &[user_event("2026-12-04T12:00:00Z", "/x")],
    );

    let files = list_files(dir.path(), window("2026-12-01", "2026-12-31")).expect("list");
    assert_eq!(files.len(), 1);
    assert_eq!(
        files[0].file_name().and_then(|n| n.to_str()),
        Some("2026-12-04.jsonl")
    );
}

#[test]
fn window_rejects_inverted_range() {
    assert!(Window::new(day("2026-12-05"), day("2026-12-01")).is_err());
}
