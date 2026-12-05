//! Fill `template.html` with the insights JSON and telemetry JSON.

use anyhow::{Result, bail};
use serde_json::Value;

/// The report template, compiled into the binary.
pub const TEMPLATE: &str = include_str!("../assets/template.html");

/// Placeholder literals in the template. Each is valid JS `null` if left unreplaced.
pub const INSIGHTS_MARK: &str = "/*__INSIGHTS_DATA__*/null";
pub const TELEMETRY_MARK: &str = "/*__TELEMETRY_DATA__*/null";

const REQUIRED_KEYS: [&str; 8] = [
    "project_areas",
    "interaction_style",
    "what_works",
    "friction_analysis",
    "suggestions",
    "on_the_horizon",
    "fun_ending",
    "at_a_glance",
];

/// Check that the insights JSON has every section the template renders.
pub fn validate_insights(value: &Value) -> Result<()> {
    let Some(object) = value.as_object() else {
        bail!("insights JSON must be a JSON object");
    };
    let missing: Vec<&str> = REQUIRED_KEYS
        .iter()
        .copied()
        .filter(|key| !object.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        bail!("insights JSON is missing keys: {}", missing.join(", "));
    }
    if object.get("_stats").is_some_and(|stats| !stats.is_array()) {
        bail!("insights JSON field _stats must be an array");
    }
    Ok(())
}

/// Serialize for embedding in a `<script>` block.
///
/// `<`, `>`, `&`, and the two JS line separators are escaped. These characters only
/// occur inside string literals, so the output is still valid JSON, and it cannot end
/// the script block early.
pub fn embed(value: &Value) -> Result<String> {
    let json = serde_json::to_string(value)?;
    Ok(json
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029"))
}

/// Replace both placeholders in one pass.
///
/// Inserted content is never scanned again, so insights JSON that contains a
/// placeholder string cannot receive a second substitution.
pub fn fill(template: &str, insights_json: &str, telemetry_json: &str) -> Result<String> {
    let mut out =
        String::with_capacity(template.len() + insights_json.len() + telemetry_json.len());
    let mut rest = template;
    let mut saw_insights = false;
    let mut saw_telemetry = false;

    loop {
        let next_insights = rest.find(INSIGHTS_MARK);
        let next_telemetry = rest.find(TELEMETRY_MARK);
        let (pos, mark, value) = match (next_insights, next_telemetry) {
            (None, None) => break,
            (Some(i), None) => (i, INSIGHTS_MARK, insights_json),
            (None, Some(t)) => (t, TELEMETRY_MARK, telemetry_json),
            (Some(i), Some(t)) if i <= t => (i, INSIGHTS_MARK, insights_json),
            (Some(_), Some(t)) => (t, TELEMETRY_MARK, telemetry_json),
        };
        out.push_str(&rest[..pos]);
        out.push_str(value);
        rest = &rest[pos + mark.len()..];
        if mark == INSIGHTS_MARK {
            saw_insights = true;
        } else {
            saw_telemetry = true;
        }
    }
    out.push_str(rest);

    if !saw_insights {
        bail!("template is missing placeholder {INSIGHTS_MARK}");
    }
    if !saw_telemetry {
        bail!("template is missing placeholder {TELEMETRY_MARK}");
    }
    Ok(out)
}
