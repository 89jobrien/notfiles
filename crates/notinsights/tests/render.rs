use notinsights::render::{INSIGHTS_MARK, TELEMETRY_MARK};
use notinsights::{TEMPLATE, embed, fill, validate_insights};
use serde_json::{Map, Value, json};

const SECTIONS: [&str; 8] = [
    "project_areas",
    "interaction_style",
    "what_works",
    "friction_analysis",
    "suggestions",
    "on_the_horizon",
    "fun_ending",
    "at_a_glance",
];

fn full_insights() -> Value {
    let mut object = Map::new();
    for key in SECTIONS {
        object.insert(key.to_string(), json!({}));
    }
    Value::Object(object)
}

#[test]
fn builtin_template_has_both_placeholders() {
    assert!(TEMPLATE.contains(INSIGHTS_MARK));
    assert!(TEMPLATE.contains(TELEMETRY_MARK));
    assert!(fill(TEMPLATE, "{}", "null").is_ok());
}

#[test]
fn fill_replaces_both_placeholders() {
    let template = format!("a {INSIGHTS_MARK} b {TELEMETRY_MARK} c");
    let out = fill(&template, "{\"x\":1}", "null").expect("fill");
    assert_eq!(out, "a {\"x\":1} b null c");
}

#[test]
fn fill_does_not_rescan_inserted_content() {
    // Insights JSON that contains the telemetry placeholder text must not be
    // substituted a second time.
    let template = format!("{INSIGHTS_MARK} | {TELEMETRY_MARK}");
    let out = fill(&template, TELEMETRY_MARK, "T").expect("fill");
    assert_eq!(out, format!("{TELEMETRY_MARK} | T"));
}

#[test]
fn fill_errors_when_a_placeholder_is_missing() {
    let only_insights = format!("only {INSIGHTS_MARK}");
    assert!(fill(&only_insights, "{}", "null").is_err());

    let only_telemetry = format!("only {TELEMETRY_MARK}");
    assert!(fill(&only_telemetry, "{}", "null").is_err());
}

#[test]
fn embed_cannot_close_a_script_block() {
    let value = json!({"s": "</script><!-- & \u{2028}"});
    let embedded = embed(&value).expect("embed");

    assert!(!embedded.contains('<'));
    assert!(!embedded.contains('>'));
    assert!(!embedded.contains('&'));
    assert!(!embedded.contains('\u{2028}'));

    // Escaping must keep the JSON intact.
    let back: Value = serde_json::from_str(&embedded).expect("still valid JSON");
    assert_eq!(back, value);
}

#[test]
fn validate_accepts_complete_insights() {
    assert!(validate_insights(&full_insights()).is_ok());
}

#[test]
fn validate_rejects_missing_section() {
    let mut value = full_insights();
    value.as_object_mut().expect("object").remove("fun_ending");
    let err = validate_insights(&value).expect_err("should fail");
    assert!(err.to_string().contains("fun_ending"));
}

#[test]
fn validate_rejects_non_object() {
    assert!(validate_insights(&json!([1, 2, 3])).is_err());
}

#[test]
fn validate_rejects_non_array_stats() {
    let mut value = full_insights();
    value
        .as_object_mut()
        .expect("object")
        .insert("_stats".to_string(), json!("nope"));
    assert!(validate_insights(&value).is_err());
}
