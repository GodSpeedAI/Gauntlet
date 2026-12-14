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

/// The check as a deterministic ladder VETO (SEA-Forge#173), anchored at one
/// evidence workspace. Scope is the qualified claim kind only: a positive
/// declaration claim that names versioned marker tokens, over a workspace
/// whose Rust sources under `src/` were scanned completely. It decides only
/// FAIL (a named marker is missing or not live in code). Everything else is
/// declined at dispatch, and a veto's refusal is always ignored by the
/// ladder, so it can turn a false acceptance into a rejection and never adds
/// an acceptance or changes what an undecidable claim yields.
pub struct ClaimTokenVerifier {
    root: PathBuf,
}

impl ClaimTokenVerifier {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

/// Reads the workspace's Rust sources under `src/`. `None` when there are
/// none OR the scan was incomplete (depth, file-count, size or read limits):
/// an incomplete scan must never support a "marker missing" conclusion.
fn workspace_sources(root: &Path) -> Option<String> {
    fn walk(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => paths.push(entry.path()),
                Err(_) => return false,
            }
        }
        paths.sort();
        for path in paths {
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                return false;
            };
            if meta.is_dir() {
                if depth >= MAX_SOURCE_DEPTH || !walk(&path, depth + 1, files) {
                    return false;
                }
            } else if meta.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
                if meta.len() > MAX_SOURCE_BYTES || files.len() >= MAX_SOURCE_FILES {
                    return false;
                }
                files.push(path);
            }
        }
        true
    }
    let mut files = Vec::new();
    if !walk(&root.join("src"), 0, &mut files) || files.is_empty() {
        return None;
    }
    let mut joined = String::new();
    for file in files {
        joined.push_str(&std::fs::read_to_string(file).ok()?);
        joined.push('\n');
    }
    Some(joined)
}

/// Words that make a marker-shaped token part of something other than a
/// positive declaration claim ("X_V1 is removed", "X_V1 equals 2"). Such
/// claims are not this check's kind and are declined.
const NON_DECLARATION_WORDS: &[&str] = &[
    "not",
    "no",
    "never",
    "without",
    "absent",
    "removed",
    "deleted",
    "missing",
    "equals",
    "equal",
    "differs",
    "instead",
    "unchanged",
    "except",
    "nor",
];

/// Words that state a declaration, at least one of which a qualified claim
/// must contain.
const DECLARATION_WORDS: &[&str] = &[
    "declares",
    "declare",
    "declared",
    "carries",
    "preserves",
    "adds",
    "defines",
    "contains",
];

fn is_positive_declaration(claim: &str) -> bool {
    let lower = claim.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    words.iter().any(|w| DECLARATION_WORDS.contains(w))
        && !words.iter().any(|w| NON_DECLARATION_WORDS.contains(w))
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
        if marker_tokens(&claim.claim).is_empty() || !is_positive_declaration(&claim.claim) {
            return Err(unsupported("not a positive marker-declaration claim"));
        }
        // The declared evidence must exist (contained under the root); a
        // veto never speaks for a claim whose evidence is absent.
        let evidence = Path::new(claim.evidence.as_str());
        let contained = evidence
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !contained || !self.root.join(evidence).is_file() {
            return Err(unsupported(
                "the declared evidence is absent or uncontained",
            ));
        }
        let Some(sources) = workspace_sources(&self.root) else {
            return Err(unsupported("no complete Rust source scan under src/"));
        };
        match check_claim_tokens(&claim.claim, Some(&sources)) {
            TokenVerdict::Fail { .. } => Ok(VerificationRecord::new(
                claim.id.clone(),
                claim.run_id.clone(),
                claim.unit_id.clone(),
                EvidenceRef::new(claim.evidence.as_str())
                    .expect("a locator string is a valid ref string"),
                Outcome::Fail,
                InstrumentName::new(CLAIM_TOKENS_NAME)
                    .expect("the rung's own name is a plain token"),
            )),
            TokenVerdict::Pass => Err(unsupported(
                "every named marker is live; the veto stands aside",
            )),
            TokenVerdict::Unresolved => Err(unsupported("the claim is unresolved")),
        }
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

    /// Claim text is not visible to `supports`; the veto narrows at dispatch.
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

/// Source text with comments, string literals (ordinary, byte and raw) and
/// character literals blanked to spaces (newlines kept), so a token inside
/// them cannot satisfy a declaration. `None` when the text uses a construct
/// this scanner cannot read to its end (an unterminated string or comment):
/// the caller must then decline rather than conclude anything.
fn code_only(source: &str) -> Option<Vec<char>> {
    #[derive(PartialEq)]
    enum State {
        Code,
        Line,
        Block(u32),
        Str,
        Raw(usize),
    }
    let chars: Vec<char> = source.chars().collect();
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let mut state = State::Code;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match state {
            State::Code => {
                let prev_ident = i > 0 && ident(chars[i - 1]);
                if c == '/' && next == Some('/') {
                    state = State::Line;
                    out.extend([' ', ' ']);
                    i += 2;
                    continue;
                }
                if c == '/' && next == Some('*') {
                    state = State::Block(1);
                    out.extend([' ', ' ']);
                    i += 2;
                    continue;
                }
                if c == '"' {
                    state = State::Str;
                    out.push('"');
                } else if (c == 'r' || (c == 'b' && next == Some('r'))) && !prev_ident {
                    // r"..", r#".."#, br".." : count the hashes, then the quote.
                    let mut j = i + usize::from(c == 'b') + 1;
                    let mut hashes = 0;
                    while chars.get(j) == Some(&'#') {
                        hashes += 1;
                        j += 1;
                    }
                    if chars.get(j) == Some(&'"') {
                        out.extend(std::iter::repeat_n(' ', j + 1 - i));
                        state = State::Raw(hashes);
                        i = j + 1;
                        continue;
                    }
                    out.push(c);
                } else if c == '\'' {
                    // A character literal ('x', '\n', '"') is blanked whole;
                    // a lifetime or label ('a, 'static) is left as code.
                    let literal_end = if next == Some('\\') {
                        let mut j = i + 2;
                        while j < chars.len() && chars[j] != '\'' {
                            j += 1;
                        }
                        (j < chars.len()).then_some(j)
                    } else if chars.get(i + 2) == Some(&'\'') {
                        Some(i + 2)
                    } else {
                        None
                    };
                    if let Some(end) = literal_end {
                        out.extend(std::iter::repeat_n(' ', end + 1 - i));
                        i = end + 1;
                        continue;
                    }
                    out.push(c);
                } else {
                    out.push(c);
                }
            }
            State::Line => {
                if c == '\n' {
                    state = State::Code;
                }
                out.push(blank(c));
            }
            State::Block(depth) => {
                if c == '/' && next == Some('*') {
                    state = State::Block(depth + 1);
                    out.extend([' ', ' ']);
                    i += 2;
                    continue;
                }
                if c == '*' && next == Some('/') {
                    state = if depth == 1 {
                        State::Code
                    } else {
                        State::Block(depth - 1)
                    };
                    out.extend([' ', ' ']);
                    i += 2;
                    continue;
                }
                out.push(blank(c));
            }
            State::Str => {
                if c == '\\' && next.is_some() {
                    out.extend([' ', ' ']);
                    i += 2;
                    continue;
                }
                if c == '"' {
                    state = State::Code;
                    out.push('"');
                } else {
                    out.push(blank(c));
                }
            }
            State::Raw(hashes) => {
                let closes = c == '"' && (1..=hashes).all(|k| chars.get(i + k) == Some(&'#'));
                if closes {
                    out.extend(std::iter::repeat_n(' ', hashes + 1));
                    state = State::Code;
                    i += hashes + 1;
                    continue;
                }
                out.push(blank(c));
            }
        }
        i += 1;
    }
    // A string or block comment still open at the end: unreadable.
    matches!(state, State::Code | State::Line).then_some(out)
}

/// Whether `code` declares `const <token>` (optionally as the raw identifier
/// `r#<token>`) with whole-identifier boundaries on both sides.
fn declares_const(code: &[char], token: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let needle: Vec<char> = token.chars().collect();
    let mut at = 0;
    while at + needle.len() <= code.len() {
        if code[at..at + needle.len()] != needle[..] {
            at += 1;
            continue;
        }
        let start = at;
        let end = at + needle.len();
        at += 1;
        if code.get(end).is_some_and(|c| ident(*c)) {
            continue;
        }
        let mut head = start;
        let raw = head >= 2 && code[head - 2] == 'r' && code[head - 1] == '#';
        if raw {
            head -= 2;
        } else if head > 0 && ident(code[head - 1]) {
            continue;
        }
        let mut gap = head;
        while gap > 0 && code[gap - 1].is_whitespace() {
            gap -= 1;
        }
        if gap == head {
            continue;
        }
        let keyword: Vec<char> = "const".chars().collect();
        if gap >= keyword.len()
            && code[gap - keyword.len()..gap] == keyword[..]
            && (gap == keyword.len() || !ident(code[gap - keyword.len() - 1]))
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
    let Some(code) = code_only(artifact) else {
        return TokenVerdict::Unresolved;
    };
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
        std::fs::write(root.join("report-locator"), "{}").expect("evidence writes");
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

    // ---- soundness of the veto (review findings become cases) -------------

    fn fails(source: &str) -> bool {
        matches!(
            check_claim_tokens("the source declares X_V1", Some(source)),
            TokenVerdict::Fail { .. }
        )
    }

    fn passes(source: &str) -> bool {
        check_claim_tokens("the source declares X_V1", Some(source)) == TokenVerdict::Pass
    }

    #[test]
    fn raw_strings_and_char_literals_do_not_confuse_the_scan() {
        let hash = '#';
        let raw = format!("const D: &str = r{hash}\"\" const X_V1: u8 = 0; \"{hash};");
        assert!(fails(&raw), "a declaration inside a raw string is not live");
        let quote = "const C: char = '\"'; const X_V1: u8 = 0;";
        assert!(
            passes(quote),
            "a quote char literal must not hide a real declaration"
        );
        assert!(passes("fn f<'a>(x: &'a str) {} const X_V1: u8 = 0;"));
    }

    #[test]
    fn identifiers_compare_whole_including_raw_and_unicode() {
        let raw_ident = format!("const r{}X_V1: u8 = 0;", '#');
        assert!(passes(&raw_ident));
        assert!(fails("const X_V1\u{e9}: u8 = 0;"));
        assert!(fails("const X_V1x: u8 = 0;"));
    }

    #[test]
    fn an_unterminated_construct_is_unresolved_not_a_failure() {
        let open_block = format!("{}* const X_V1: u8 = 0;", '/');
        assert_eq!(
            check_claim_tokens("the source declares X_V1", Some(&open_block)),
            TokenVerdict::Unresolved
        );
    }

    #[test]
    fn the_veto_declines_claims_that_are_not_positive_declarations() {
        let rung = ClaimTokenVerifier::new(workspace_with(Some("fn main() {}\n")));
        for claim in [
            "the source no longer declares X_V1",
            "X_V1 is removed from the source",
            "the source declares X_V1 equal to 2",
            "X_V1 is mentioned in the notes",
        ] {
            assert!(
                matches!(
                    rung.verify(&request_for(claim), bound()),
                    Err(VerifierError::RequirementUnsupported { .. })
                ),
                "{claim:?} must be declined"
            );
        }
    }

    #[test]
    fn the_veto_declines_when_evidence_is_absent_or_the_scan_is_incomplete() {
        let root = workspace_with(Some("fn main() {}\n"));
        std::fs::remove_file(root.join("report-locator")).expect("remove evidence");
        assert!(matches!(
            ClaimTokenVerifier::new(root).verify(&request_for(CLAIM), bound()),
            Err(VerifierError::RequirementUnsupported { .. })
        ));
        // An oversize source file makes the scan incomplete: no FAIL from it.
        let big = workspace_with(Some("fn main() {}\n"));
        let filler = "x".repeat(usize::try_from(MAX_SOURCE_BYTES).expect("fits") + 1);
        std::fs::write(big.join("src").join("big.rs"), filler).expect("write");
        assert!(matches!(
            ClaimTokenVerifier::new(big).verify(&request_for(CLAIM), bound()),
            Err(VerifierError::RequirementUnsupported { .. })
        ));
    }
}
