//! Render `/insights` JSON and optional telemetry into a standalone HTML report.

use anyhow::{Context, Result, bail};
use chrono::Local;
use clap::Parser;
use notinsights::{TEMPLATE, embed, fill, validate_insights};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Render an insights report as one self-contained HTML file.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Insights JSON, as produced by /insights.
    insights: PathBuf,

    /// Telemetry JSON from vector-analyze. If the file is missing, the report
    /// says telemetry is unavailable.
    #[arg(long)]
    telemetry: Option<PathBuf>,

    /// Template to use instead of the built-in one.
    #[arg(long)]
    template: Option<PathBuf>,

    /// Output file. Defaults to ~/.claude/usage-data/report-YYYYMMDD.html.
    #[arg(long)]
    out: Option<PathBuf>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let raw = std::fs::read_to_string(&cli.insights)
        .with_context(|| format!("cannot read {}", cli.insights.display()))?;
    let insights: Value = serde_json::from_str(&raw)
        .with_context(|| format!("{} is not valid JSON", cli.insights.display()))?;
    validate_insights(&insights)?;

    let telemetry = read_telemetry(cli.telemetry.as_deref())?;

    let template = match &cli.template {
        Some(path) => std::fs::read_to_string(path)
            .with_context(|| format!("cannot read template {}", path.display()))?,
        None => TEMPLATE.to_string(),
    };
    let html = fill(&template, &embed(&insights)?, &embed(&telemetry)?)?;

    let out = match cli.out {
        Some(path) => std::path::absolute(&path)
            .with_context(|| format!("cannot resolve {}", path.display()))?,
        None => dirs::home_dir().context("no home directory")?.join(format!(
            ".claude/usage-data/report-{}.html",
            Local::now().format("%Y%m%d")
        )),
    };
    std::fs::write(&out, &html).with_context(|| format!("cannot write {}", out.display()))?;

    let written = std::fs::metadata(&out)
        .with_context(|| format!("cannot stat {}", out.display()))?
        .len();
    if written == 0 {
        bail!("wrote an empty file: {}", out.display());
    }

    println!("HTML: {}", out.display());
    println!("URL: file://{}", out.display());
    Ok(())
}

/// `Null` when there is no telemetry. The template renders that as unavailable.
fn read_telemetry(path: Option<&Path>) -> Result<Value> {
    match path {
        Some(path) if path.exists() => {
            let raw = std::fs::read_to_string(path)
                .with_context(|| format!("cannot read telemetry {}", path.display()))?;
            serde_json::from_str(&raw)
                .with_context(|| format!("telemetry {} is not valid JSON", path.display()))
        }
        Some(path) => {
            eprintln!(
                "render-insights: telemetry {} not found; rendering without it",
                path.display()
            );
            Ok(Value::Null)
        }
        None => Ok(Value::Null),
    }
}
