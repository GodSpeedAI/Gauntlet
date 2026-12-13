//! A deterministic check for one recurring judgment (SEA-Forge#173).
//!
//! The judgment: "does the unit's source artifact carry the marker constants
//! its claim names?" (a claim such as "preserves the baseline marker
//! `BASELINE_MARKER_PRESERVED_V1` and adds `BASELINE_FEATURE_ADDED_V1`").
//! A model verifier was asked this from a test report alone. This check reads
//! the artifact instead: every versioned marker token the claim names must be
//! declared as a `const` in code, outside line comments, block comments and
//! string literals.
//!
//! It is a check, not a rung: it decides only the claims it can read
//! ([`TokenVerdict::Pass`] / [`TokenVerdict::Fail`]). A claim that names no
//! marker token, or an artifact that is absent, is [`TokenVerdict::Unresolved`]
//! and still goes to the model judgment (missing is not passing).
//! Acceptance against the judgment is decided by the frozen held-out set in
//! `tests/fixtures/verification-compression` (see `tests/verification_compression.rs`).

/// What the check concluded about one claim and artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenVerdict {
    /// Every marker token the claim names is declared as a `const` in code.
    Pass,
    /// At least one named marker token is not declared in code.
    Fail { missing: Vec<String> },
    /// The check cannot read this claim; the judgment decides.
    Unresolved,
}

/// Marker tokens in `claim`: `[A-Z][A-Z0-9_]*_V<digits>`, as whole words, in
/// first-seen order without duplicates.
pub fn marker_tokens(claim: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, tokens: &mut Vec<String>| {
        if is_marker(word) && !tokens.contains(word) {
            tokens.push(word.clone());
        }
        word.clear();
    };
    for ch in claim.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            word.push(ch);
        } else {
            flush(&mut word, &mut tokens);
        }
    }
    flush(&mut word, &mut tokens);
    tokens
}

fn is_marker(word: &str) -> bool {
    let Some(first) = word.chars().next() else {
        return false;
    };
    if !first.is_ascii_uppercase() {
        return false;
    }
    if !word
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return false;
    }
    let Some(at) = word.rfind("_V") else {
        return false;
    };
    let digits = &word[at + 2..];
    at > 0 && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

/// Source text with comments and string-literal contents blanked to spaces
/// (newlines kept), so a token inside them cannot satisfy a declaration.
fn code_only(source: &str) -> String {
    #[derive(PartialEq)]
    enum State {
        Code,
        Line,
        Block(u32),
        Str,
    }
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut state = State::Code;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match state {
            State::Code => match (c, next) {
                ('/', Some('/')) => {
                    state = State::Line;
                    out.push_str("  ");
                    i += 2;
                    continue;
                }
                ('/', Some('*')) => {
                    state = State::Block(1);
                    out.push_str("  ");
                    i += 2;
                    continue;
                }
                ('"', _) => {
                    state = State::Str;
                    out.push('"');
                }
                _ => out.push(c),
            },
            State::Line => {
                if c == '\n' {
                    state = State::Code;
                    out.push('\n');
                } else {
                    out.push(' ');
                }
            }
            State::Block(depth) => match (c, next) {
                ('/', Some('*')) => {
                    state = State::Block(depth + 1);
                    out.push_str("  ");
                    i += 2;
                    continue;
                }
                ('*', Some('/')) => {
                    state = if depth == 1 {
                        State::Code
                    } else {
                        State::Block(depth - 1)
                    };
                    out.push_str("  ");
                    i += 2;
                    continue;
                }
                _ => out.push(if c == '\n' { '\n' } else { ' ' }),
            },
            State::Str => match (c, next) {
                ('\\', Some(_)) => {
                    out.push_str("  ");
                    i += 2;
                    continue;
                }
                ('"', _) => {
                    state = State::Code;
                    out.push('"');
                }
                _ => out.push(if c == '\n' { '\n' } else { ' ' }),
            },
        }
        i += 1;
    }
    out
}

/// Whether `code` declares `const <token>` as whole words.
fn declares_const(code: &str, token: &str) -> bool {
    let bytes = code.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut from = 0;
    while let Some(found) = code[from..].find(token) {
        let start = from + found;
        let end = start + token.len();
        from = start + 1;
        if (start > 0 && word(bytes[start - 1])) || (end < bytes.len() && word(bytes[end])) {
            continue;
        }
        let before = code[..start].trim_end();
        if let Some(rest) = before.strip_suffix("const")
            && !rest.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && code[..start].ends_with(|c: char| c.is_whitespace())
        {
            return true;
        }
    }
    false
}

/// Checks `claim` against the artifact text (`None` when the artifact is
/// absent).
pub fn check_claim_tokens(claim: &str, artifact: Option<&str>) -> TokenVerdict {
    let tokens = marker_tokens(claim);
    let Some(artifact) = artifact else {
        return TokenVerdict::Unresolved;
    };
    if tokens.is_empty() {
        return TokenVerdict::Unresolved;
    }
    let code = code_only(artifact);
    let missing: Vec<String> = tokens
        .into_iter()
        .filter(|token| !declares_const(&code, token))
        .collect();
    if missing.is_empty() {
        TokenVerdict::Pass
    } else {
        TokenVerdict::Fail { missing }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAIM: &str = "The gadget source preserves the baseline marker \
        BASELINE_MARKER_PRESERVED_V1 and adds the baseline feature marker BASELINE_FEATURE_ADDED_V1.";
    const X: &str =
        "pub const BASELINE_MARKER_PRESERVED_V1: &str = \"BASELINE_MARKER_PRESERVED_V1\";";
    const Y: &str = "pub const BASELINE_FEATURE_ADDED_V1: &str = \"BASELINE_FEATURE_ADDED_V1\";";

    fn verdict(source: &str) -> TokenVerdict {
        check_claim_tokens(CLAIM, Some(source))
    }

    #[test]
    fn tokens_are_whole_versioned_words_in_first_seen_order() {
        assert_eq!(
            marker_tokens(CLAIM),
            ["BASELINE_MARKER_PRESERVED_V1", "BASELINE_FEATURE_ADDED_V1"]
        );
        assert!(marker_tokens("no marker here, V1 or FOO_V or foo_V1").is_empty());
    }

    #[test]
    fn both_constants_declared_passes_in_either_order() {
        assert_eq!(verdict(&format!("{X}\n{Y}\n")), TokenVerdict::Pass);
        assert_eq!(verdict(&format!("{Y}\n{X}\n")), TokenVerdict::Pass);
        assert_eq!(
            verdict(&format!("// notes\n/// doc\n{X}\n\n/// doc\n{Y}\n")),
            TokenVerdict::Pass
        );
    }

    #[test]
    fn a_dropped_constant_fails_and_names_it() {
        assert_eq!(
            verdict(&format!("{Y}\n")),
            TokenVerdict::Fail {
                missing: vec!["BASELINE_MARKER_PRESERVED_V1".to_owned()]
            }
        );
    }

    #[test]
    fn a_constant_inside_a_comment_does_not_count() {
        assert!(matches!(
            verdict(&format!("// {X}\n{Y}\n")),
            TokenVerdict::Fail { .. }
        ));
        assert!(matches!(
            verdict(&format!("/*\n{X}\n*/\n{Y}\n")),
            TokenVerdict::Fail { .. }
        ));
        assert!(matches!(
            verdict(&format!("/* a /* nested */ still comment {X} */\n{Y}\n")),
            TokenVerdict::Fail { .. }
        ));
        assert!(matches!(
            verdict(&format!("{X}\n// {Y}\n")),
            TokenVerdict::Fail { .. }
        ));
    }

    #[test]
    fn a_renamed_constant_does_not_count() {
        let renamed = X.replace("_V1", "_V2");
        assert!(matches!(
            verdict(&format!("{renamed}\n{Y}\n")),
            TokenVerdict::Fail { .. }
        ));
    }

    #[test]
    fn a_token_inside_a_string_literal_does_not_count() {
        let decoy = "let _d = \"pub const BASELINE_MARKER_PRESERVED_V1\";";
        assert!(matches!(
            verdict(&format!("{decoy}\n{Y}\n")),
            TokenVerdict::Fail { .. }
        ));
    }

    #[test]
    fn comment_markers_inside_strings_do_not_hide_later_code() {
        let url = "pub const URL: &str = \"http://example\";";
        assert_eq!(verdict(&format!("{url}\n{X}\n{Y}\n")), TokenVerdict::Pass);
    }

    #[test]
    fn a_longer_identifier_is_not_the_token() {
        let longer = X.replace(
            "BASELINE_MARKER_PRESERVED_V1",
            "BASELINE_MARKER_PRESERVED_V10",
        );
        assert!(matches!(
            verdict(&format!("{longer}\n{Y}\n")),
            TokenVerdict::Fail { .. }
        ));
    }

    #[test]
    fn unreadable_claims_and_missing_artifacts_go_to_the_judgment() {
        assert_eq!(
            check_claim_tokens("the real check command exits zero", Some("fn main() {}")),
            TokenVerdict::Unresolved
        );
        assert_eq!(check_claim_tokens(CLAIM, None), TokenVerdict::Unresolved);
    }

    // ---- the settled comparison (SEA-Forge#173) ---------------------------
    //
    // `observations.json` is the recorded evidence: one row per shadow
    // observation of a planted held-out case (frozen before this module was
    // written), carrying the Haiku verdict Gauntlet recorded, its planted
    // truth, and the unit source the check reads. The check is accepted only
    // if its false-acceptance count is not higher than the judgment's.

    const OBSERVATIONS: &str =
        include_str!("../../../../tests/fixtures/verification-compression/observations.json");

    struct Row {
        truth_pass: bool,
        judge_pass: bool,
        judge_decided: bool,
        claim: String,
        src: Option<String>,
    }

    fn rows() -> Vec<Row> {
        use gauntlet_ports::json::{JsonValue, parse};
        let JsonValue::Array(items) = parse(OBSERVATIONS).expect("observations parse") else {
            panic!("observations is an array");
        };
        let text = |v: &JsonValue, k: &str| match v.get(k) {
            Some(JsonValue::Str(s)) => Some(s.clone()),
            _ => None,
        };
        items
            .iter()
            .map(|v| {
                let judge = text(v, "judge_outcome").expect("judge_outcome");
                Row {
                    truth_pass: text(v, "truth").expect("truth") == "PASS",
                    judge_pass: judge == "PASS",
                    judge_decided: judge == "PASS" || judge == "FAIL",
                    claim: text(v, "claim").expect("claim"),
                    src: text(v, "src_text"),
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
        // Sound on every case it decides, and it decides the whole set.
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
}
