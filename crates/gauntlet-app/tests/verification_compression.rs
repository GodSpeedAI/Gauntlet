//! The settled comparison for SEA-Forge#173: one judgment (does a unit's
//! source declare the versioned marker constants its claim names?) against the
//! deterministic check `verify::claim_tokens`. The recorded evidence is the
//! committed `tests/fixtures/verification-compression/observations.json`:
//! planted cases frozen before the check was written, each with the Haiku
//! verdict Gauntlet recorded. The check is accepted only if its false
//! acceptances do not exceed the judgment's.

use std::path::PathBuf;

use gauntlet_app::verify::claim_tokens::{TokenVerdict, check_claim_tokens};
use gauntlet_ports::json::{JsonValue, parse};

fn observations() -> Vec<JsonValue> {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    let file = root
        .join("tests")
        .join("fixtures")
        .join("verification-compression")
        .join("observations.json");
    let text = std::fs::read_to_string(&file).expect("the recorded observations read");
    let JsonValue::Array(items) = parse(&text).expect("observations parse") else {
        panic!("observations is an array");
    };
    items
}

fn text(row: &JsonValue, key: &str) -> Option<String> {
    match row.get(key) {
        Some(JsonValue::Str(value)) => Some(value.clone()),
        _ => None,
    }
}

struct Row {
    truth_pass: bool,
    judge_pass: bool,
    judge_decided: bool,
    claim: String,
    src: Option<String>,
}

fn rows() -> Vec<Row> {
    observations()
        .iter()
        .map(|row| {
            let judge = text(row, "judge_outcome").expect("judge_outcome");
            Row {
                truth_pass: text(row, "truth").expect("truth") == "PASS",
                judge_pass: judge == "PASS",
                judge_decided: judge == "PASS" || judge == "FAIL",
                claim: text(row, "claim").expect("claim"),
                src: text(row, "src_text"),
            }
        })
        .collect()
}

#[test]
fn the_check_is_accepted_only_if_its_false_acceptances_do_not_exceed_the_judgments() {
    let rows = rows();
    assert!(
        rows.len() >= 20,
        "at least 20 labelled observations: {}",
        rows.len()
    );
    let judgment_fa = rows
        .iter()
        .filter(|r| r.judge_pass && !r.truth_pass)
        .count();
    let (mut check_fa, mut check_fr, mut unresolved) = (0, 0, 0);
    for r in &rows {
        match check_claim_tokens(&r.claim, r.src.as_deref()) {
            TokenVerdict::Pass if !r.truth_pass => check_fa += 1,
            TokenVerdict::Fail { .. } if r.truth_pass => check_fr += 1,
            TokenVerdict::Unresolved => unresolved += 1,
            _ => {}
        }
    }
    assert_eq!(
        (check_fr, unresolved),
        (0, 0),
        "check false rejections / unresolved"
    );
    assert!(
        check_fa <= judgment_fa,
        "check false acceptances {check_fa} exceed the judgment's {judgment_fa}"
    );
}

#[test]
fn the_check_decides_at_least_every_case_the_recorded_judgment_decided() {
    let rows = rows();
    let judged = rows.iter().filter(|r| r.judge_decided).count();
    assert!(judged > 0, "the recorded judgment decided some cases");
    let decided_by_check = rows
        .iter()
        .filter(|r| check_claim_tokens(&r.claim, r.src.as_deref()) != TokenVerdict::Unresolved)
        .count();
    assert!(decided_by_check >= judged);
}
