//! Aggregate Vector JSONL telemetry and render the `/insights` report.
//!
//! - [`telemetry`] reads `YYYY-MM-DD.jsonl[.gz]` files and produces a [`Telemetry`] summary.
//! - [`render`] validates the insights JSON and fills the HTML template.
//! - The `vector-analyze` and `render-insights` binaries wire these together.

pub mod render;
pub mod telemetry;

pub use render::{TEMPLATE, embed, fill, validate_insights};
pub use telemetry::{Telemetry, Window, analyze_dir, list_files};
