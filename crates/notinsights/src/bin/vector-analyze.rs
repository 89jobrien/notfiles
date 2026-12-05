//! Aggregate Vector JSONL logs into telemetry JSON for `render-insights`.

use anyhow::{Context, Result};
use chrono::NaiveDate;
use clap::Parser;
use notinsights::{Window, analyze_dir};
use std::path::PathBuf;

/// Summarize Vector logs (`YYYY-MM-DD.jsonl[.gz]`) as telemetry JSON.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Log directory. Defaults to ~/logs/ai/vector.
    #[arg(long)]
    dir: Option<PathBuf>,

    /// First day to include, YYYY-MM-DD (inclusive, local time).
    #[arg(long, value_parser = parse_day)]
    from: Option<NaiveDate>,

    /// Last day to include, YYYY-MM-DD (inclusive, local time).
    #[arg(long, value_parser = parse_day)]
    to: Option<NaiveDate>,

    /// Write JSON here instead of stdout.
    #[arg(long)]
    out: Option<PathBuf>,
}

fn parse_day(s: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| e.to_string())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let dir = match cli.dir {
        Some(dir) => dir,
        None => dirs::home_dir()
            .context("no home directory")?
            .join("logs/ai/vector"),
    };
    let all = Window::all();
    let window = Window::new(cli.from.unwrap_or(all.from), cli.to.unwrap_or(all.to))?;

    let telemetry = analyze_dir(&dir, window)?;
    let json = serde_json::to_string_pretty(&telemetry)?;

    match cli.out {
        Some(path) => {
            std::fs::write(&path, &json)
                .with_context(|| format!("cannot write {}", path.display()))?;
            eprintln!(
                "vector-analyze: wrote {} ({} events, {} files read, {} skipped)",
                path.display(),
                telemetry.events,
                telemetry.files_read.len(),
                telemetry.files_skipped.len(),
            );
        }
        None => println!("{json}"),
    }
    Ok(())
}
