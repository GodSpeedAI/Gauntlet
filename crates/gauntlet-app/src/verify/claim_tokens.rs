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

use std::path::{Path, PathBuf};

use gauntlet_domain::{
    EvidenceRef, EvidenceRequirement, InstrumentName, Outcome, VerificationRecord,
};
use gauntlet_ports::deadline::Deadline;
use gauntlet_ports::observer::InstrumentIdentity;
use gauntlet_ports::verifier::{VerificationRequest, Verifier, VerifierError};

/// The rung's instrument name.
pub const CLAIM_TOKENS_NAME: &str = "gauntlet-verify-claim-tokens";

/// Source files read per claim, and the byte cap per file: a bounded read.
const MAX_SOURCE_FILES: usize = 64;
const MAX_SOURCE_BYTES: u64 = 256 * 1024;
const MAX_SOURCE_DEPTH: usize = 4;

/// The check as a deterministic ladder rung (SEA-Forge#173), anchored at one
/// evidence workspace. Scope is the qualified claim kind only: a claim that
/// names versioned marker tokens, over a workspace with Rust sources under
/// `src/`. Anything else is declined at dispatch
/// ([`VerifierError::RequirementUnsupported`]), which the ladder treats as
/// "never decided" and passes to the next rung, so unresolved claims still
/// reach the model judgment. The rung sits at position 5, behind every
/// instrument that already decides a requirement kind; it never overrides one.
pub struct ClaimTokenVerifier {
    root: PathBuf,
}

impl ClaimTokenVerifier {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

fn collect_sources(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if out.len() >= MAX_SOURCE_FILES {
            return;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() && depth < MAX_SOURCE_DEPTH {
            collect_sources(&path, depth + 1, out);
        } else if meta.is_file()
            && meta.len() <= MAX_SOURCE_BYTES
            && path.extension().is_some_and(|ext| ext == "rs")
        {
            out.push(path);
        }
    }
}

/// The workspace's Rust sources under `src/`, concatenated; `None` when there
/// are none.
fn workspace_sources(root: &Path) -> Option<String> {
    let mut files = Vec::new();
    collect_sources(&root.join("src"), 0, &mut files);
    if files.is_empty() {
        return None;
    }
    let mut joined = String::new();
    for file in files {
        joined.push_str(&std::fs::read_to_string(file).ok()?);
        joined.push('\n');
    }
    Some(joined)
}

impl Verifier for ClaimTokenVerifier {
    fn verify(
        &self,
        claim: &VerificationRequest,
        _deadline: Deadline,
    ) -> Result<VerificationRecord, VerifierError> {
        let unsupported = |detail: &str| VerifierError::RequirementUnsupported {
            detail: detail.to_owned(),
        };
        if marker_tokens(&claim.claim).is_empty() {
            return Err(unsupported("the claim names no versioned marker token"));
        }
        let Some(sources) = workspace_sources(&self.root) else {
            return Err(unsupported("the workspace has no Rust source under src/"));
        };
        let outcome = match check_claim_tokens(&claim.claim, Some(&sources)) {
            TokenVerdict::Fail { .. } => Outcome::Fail,
            TokenVerdict::Pass => {
                return Err(unsupported(
                    "every named marker is live; the veto stands aside",
                ));
            }
            TokenVerdict::Unresolved => return Err(unsupported("the claim is unresolved")),
        };
        Ok(VerificationRecord::new(
            claim.id.clone(),
            claim.run_id.clone(),
            claim.unit_id.clone(),
            EvidenceRef::new(claim.evidence.as_str())
                .expect("a locator string is a valid ref string"),
            outcome,
            InstrumentName::new(CLAIM_TOKENS_NAME).expect("the rung's own name is a plain token"),
        ))
    }

    fn is_deterministic(&self) -> bool {
        true
    }

    fn instrument(&self) -> InstrumentIdentity {
        InstrumentIdentity::new(
            InstrumentName::new(CLAIM_TOKENS_NAME).expect("plain token"),
            env!("CARGO_PKG_VERSION").to_owned(),
        )
    }

    /// Claim text is not visible to `supports`, so the rung declares every
    /// requirement and narrows to its qualified kind at dispatch.
    fn supports(&self, _requirement: &EvidenceRequirement) -> bool {
        true
    }
}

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

    /// `//` spelled without a leading-slash string literal.
    fn line_comment(text: &str) -> String {
        format!("{0}{0} {1}", '/', text)
    }

    fn block_comment(text: &str) -> String {
        format!("{0}*\n{1}\n*{0}", '/', text)
    }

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
            verdict(&format!(
                "{}\n{}\n{X}\n\n{}\n{Y}\n",
                line_comment("notes"),
                line_comment(&format!("{} doc", '/')),
                line_comment(&format!("{} doc", '/'))
            )),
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
            verdict(&format!("{}\n{Y}\n", line_comment(X))),
            TokenVerdict::Fail { .. }
        ));
        assert!(matches!(
            verdict(&format!("{}\n{Y}\n", block_comment(X))),
            TokenVerdict::Fail { .. }
        ));
        assert!(matches!(
            verdict(&format!(
                "{0}* a {0}* nested *{0} still comment {X} *{0}\n{Y}\n",
                '/'
            )),
            TokenVerdict::Fail { .. }
        ));
        assert!(matches!(
            verdict(&format!("{X}\n{}\n", line_comment(Y))),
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
        let url = format!("pub const URL: &str = \"http:{0}{0}example\";", '/');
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

    // ---- the rung: scoped to the qualified claim kind ---------------------

    use gauntlet_domain::{
        EvidenceKind, EvidenceLocator, Producer, RunId, UnitId, VerificationRef,
    };

    fn workspace_with(source: Option<&str>) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "gauntlet-claim-tokens-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&root).expect("the scratch workspace is creatable");
        if let Some(source) = source {
            std::fs::create_dir_all(root.join("src")).expect("src is creatable");
            std::fs::write(root.join("src").join("gadget.rs"), source).expect("source writes");
        }
        root
    }

    fn request_for(claim: &str) -> VerificationRequest {
        VerificationRequest {
            id: VerificationRef::new("vrf-token-1").expect("ref"),
            run_id: RunId::new("01ARZ3NDEKTSV4RRFFQ69G5FAV").expect("run"),
            unit_id: UnitId::new("AK-961").expect("unit"),
            claim: claim.to_owned(),
            requirement: EvidenceRequirement::new(
                EvidenceKind::TestReport,
                EvidenceLocator::new("report-locator").expect("locator"),
                Producer::Instrument,
            ),
            evidence: EvidenceLocator::new("report-locator").expect("locator"),
        }
    }

    fn bound() -> Deadline {
        Deadline::at_epoch(gauntlet_domain::EpochSeconds::new(u64::MAX / 2))
    }

    #[test]
    fn the_rung_vetoes_a_missing_marker_and_stands_aside_for_a_pass() {
        let good = workspace_with(Some(&format!("{X}\n{Y}\n")));
        let bad = workspace_with(Some(&format!("{}\n{Y}\n", line_comment(X))));
        assert!(matches!(
            ClaimTokenVerifier::new(good).verify(&request_for(CLAIM), bound()),
            Err(VerifierError::RequirementUnsupported { .. })
        ));
        let fail = ClaimTokenVerifier::new(bad)
            .verify(&request_for(CLAIM), bound())
            .expect("decided");
        assert_eq!(fail.outcome(), Outcome::Fail);
        assert!(ClaimTokenVerifier::new(workspace_with(None)).is_deterministic());
    }

    #[test]
    fn the_rung_declines_every_claim_outside_the_qualified_kind() {
        let root = workspace_with(Some(&format!("{X}\n{Y}\n")));
        let rung = ClaimTokenVerifier::new(root);
        // No marker token named: never decided, even over a readable source.
        for claim in [
            "the real check command runs the gadget check and exits zero",
            "the report shows no regressions in version V2",
            "",
        ] {
            assert!(
                matches!(
                    rung.verify(&request_for(claim), bound()),
                    Err(VerifierError::RequirementUnsupported { .. })
                ),
                "{claim:?} must be declined"
            );
        }
        // A qualified claim over a workspace with no Rust source: declined.
        let empty = ClaimTokenVerifier::new(workspace_with(None));
        assert!(matches!(
            empty.verify(&request_for(CLAIM), bound()),
            Err(VerifierError::RequirementUnsupported { .. })
        ));
    }
}
