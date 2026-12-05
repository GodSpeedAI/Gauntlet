//! `model_judgment_observation@v1` and `judgment_label@v1` — the two
//! append-only record kinds behind shadow model judgment (issue #46).
//!
//! A SHADOW judgment is the model rung's verdict over a claim a
//! deterministic rung already decided. It is an OBSERVATION: it never
//! decides, never settles, and never changes the run's outcome. A LABEL is
//! the ground truth for one observation. The ruler (the label) and the
//! evaluator (the model) stay separate: a label is written only by the
//! runtime from a deterministic record, or by the owner through the CLI —
//! never by the model rung.
//!
//! Both kinds are append-only and strictly decoded: unknown keys are
//! rejected, so a stored document is never partially parsed into state.
//! The detail text is model output (untrusted input, spec 21.2); it is
//! admitted only after being capped at [`MODEL_JUDGMENT_DETAIL_CAP`] bytes.

use core::fmt;

use gauntlet_domain::{EpochSeconds, IterationNo, Outcome, RunId, UnitId, VerificationRef};

use crate::json::{self, JsonNumber, JsonValue};
use crate::verification_record::RequirementDoc;

/// Schema token of the shadow observation record.
pub const MODEL_JUDGMENT_OBSERVATION_SCHEMA: &str = "model_judgment_observation@v1";
/// Schema token of the ground-truth label record.
pub const JUDGMENT_LABEL_SCHEMA: &str = "judgment_label@v1";
/// The stated cap on the stored model rationale, in bytes. Longer text is
/// cut at a character boundary and ends with [`DETAIL_TRUNCATION_MARK`].
pub const MODEL_JUDGMENT_DETAIL_CAP: usize = 16 * 1024;
/// Appended to a rationale that was cut at the cap.
pub const DETAIL_TRUNCATION_MARK: &str = " [truncated at the detail cap]";
/// The `label_source` prefix of an automatic label; the instrument name
/// follows (`deterministic:<instrument>`).
pub const DETERMINISTIC_LABEL_PREFIX: &str = "deterministic:";
/// The `label_source` of an owner label.
pub const OWNER_LABEL_SOURCE: &str = "owner";

/// Decode and construction failures — typed by locus, never a string alone.
#[derive(Debug, Clone, PartialEq)]
pub enum JudgmentDocError {
    Json(String),
    SchemaUnsupported {
        found: String,
    },
    UnknownField {
        field: String,
    },
    MissingField {
        field: &'static str,
    },
    TypeInvalid {
        field: &'static str,
        expected: &'static str,
    },
    ValueInvalid {
        field: &'static str,
        detail: String,
    },
}

impl fmt::Display for JudgmentDocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(detail) => write!(f, "judgment record: {detail}"),
            Self::SchemaUnsupported { found } => {
                write!(
                    f,
                    "judgment record: schema token {found:?} is not supported"
                )
            }
            Self::UnknownField { field } => {
                write!(f, "judgment record rejects unknown field {field:?}")
            }
            Self::MissingField { field } => {
                write!(f, "judgment record is missing field {field:?}")
            }
            Self::TypeInvalid { field, expected } => {
                write!(f, "judgment record field {field:?} is not {expected}")
            }
            Self::ValueInvalid { field, detail } => {
                write!(f, "judgment record field {field:?}: {detail}")
            }
        }
    }
}

impl std::error::Error for JudgmentDocError {}

/// The model's verdict on a shadowed claim. `Error` is an instrument
/// failure (runner error, timeout, unparsable result) observed in shadow —
/// recorded, never propagated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModelOutcome {
    Pass,
    Fail,
    Inconclusive,
    Error,
}

impl ModelOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Inconclusive => "INCONCLUSIVE",
            Self::Error => "ERROR",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "PASS" => Some(Self::Pass),
            "FAIL" => Some(Self::Fail),
            "INCONCLUSIVE" => Some(Self::Inconclusive),
            "ERROR" => Some(Self::Error),
            _ => None,
        }
    }
}

impl From<Outcome> for ModelOutcome {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Pass => Self::Pass,
            Outcome::Fail => Self::Fail,
            Outcome::Inconclusive => Self::Inconclusive,
        }
    }
}

impl fmt::Display for ModelOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A label's ground truth: only PASS or FAIL. INCONCLUSIVE is not a truth,
/// so it cannot be constructed here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Truth {
    Pass,
    Fail,
}

impl Truth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "PASS" => Some(Self::Pass),
            "FAIL" => Some(Self::Fail),
            _ => None,
        }
    }

    /// The truth a decided outcome carries; INCONCLUSIVE carries none.
    pub fn from_outcome(outcome: Outcome) -> Option<Self> {
        match outcome {
            Outcome::Pass => Some(Self::Pass),
            Outcome::Fail => Some(Self::Fail),
            Outcome::Inconclusive => None,
        }
    }
}

impl fmt::Display for Truth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Caps model-produced text at [`MODEL_JUDGMENT_DETAIL_CAP`] bytes and
/// replaces every NUL (U+0000) with U+FFFD: Postgres `jsonb` refuses
/// `\u0000`, so one NUL in a rationale would fail the whole observation
/// insert (the partial unique index casts the payload to `jsonb`).
pub fn cap_detail(detail: &str) -> String {
    let detail = detail.replace('\0', "\u{FFFD}");
    if detail.len() <= MODEL_JUDGMENT_DETAIL_CAP {
        return detail;
    }
    let mut end = MODEL_JUDGMENT_DETAIL_CAP;
    while !detail.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{DETAIL_TRUNCATION_MARK}", &detail[..end])
}

/// Everything a `model_judgment_observation@v1` carries besides its schema
/// token.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelJudgmentObservationContent {
    pub observation_id: String,
    pub run_id: RunId,
    pub iteration_no: IterationNo,
    pub unit_id: UnitId,
    /// The decided record this observation shadows.
    pub verification_ref: VerificationRef,
    pub claim: String,
    pub requirement: RequirementDoc,
    pub model_outcome: ModelOutcome,
    /// The model's rationale (capped, see [`cap_detail`]) or, for `ERROR`,
    /// the failure description.
    pub detail: String,
    pub runner: String,
    pub model: String,
    pub prompt_sha256: String,
    pub input_sha256: String,
    pub produced_at: EpochSeconds,
}

/// The typed `model_judgment_observation@v1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelJudgmentObservationDoc {
    content: ModelJudgmentObservationContent,
}

const OBSERVATION_FIELDS: &[&str] = &[
    "schema",
    "observation_id",
    "run_id",
    "iteration_no",
    "unit_id",
    "verification_ref",
    "claim",
    "requirement",
    "model_outcome",
    "detail",
    "runner",
    "model",
    "prompt_sha256",
    "input_sha256",
    "produced_at",
];

const LABEL_FIELDS: &[&str] = &[
    "schema",
    "observation_id",
    "truth",
    "label_source",
    "labelled_by",
    "labelled_at",
    "note",
];

fn plain_token(field: &'static str, value: &str) -> Result<(), JudgmentDocError> {
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        return Err(JudgmentDocError::ValueInvalid {
            field,
            detail: "must be non-empty and contain no whitespace".to_owned(),
        });
    }
    Ok(())
}

fn sha256_hex(field: &'static str, value: &str) -> Result<(), JudgmentDocError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(JudgmentDocError::ValueInvalid {
            field,
            detail: "must be 64 lowercase hex characters".to_owned(),
        });
    }
    Ok(())
}

impl ModelJudgmentObservationDoc {
    /// Adopts the content after validating its shape.
    pub fn new(content: ModelJudgmentObservationContent) -> Result<Self, JudgmentDocError> {
        plain_token("observation_id", &content.observation_id)?;
        plain_token("runner", &content.runner)?;
        plain_token("model", &content.model)?;
        sha256_hex("prompt_sha256", &content.prompt_sha256)?;
        sha256_hex("input_sha256", &content.input_sha256)?;
        if content.detail.len() > MODEL_JUDGMENT_DETAIL_CAP + DETAIL_TRUNCATION_MARK.len() {
            return Err(JudgmentDocError::ValueInvalid {
                field: "detail",
                detail: format!("exceeds the {MODEL_JUDGMENT_DETAIL_CAP}-byte cap"),
            });
        }
        Ok(Self { content })
    }

    pub fn content(&self) -> &ModelJudgmentObservationContent {
        &self.content
    }

    pub fn observation_id(&self) -> &str {
        &self.content.observation_id
    }

    pub fn run_id(&self) -> &RunId {
        &self.content.run_id
    }

    pub fn produced_at(&self) -> EpochSeconds {
        self.content.produced_at
    }

    /// Canonical serialization: fixed key order, `schema` first.
    pub fn to_json(&self) -> String {
        let c = &self.content;
        JsonValue::Object(vec![
            str_entry("schema", MODEL_JUDGMENT_OBSERVATION_SCHEMA),
            str_entry("observation_id", &c.observation_id),
            str_entry("run_id", c.run_id.as_str()),
            uint_entry("iteration_no", u64::from(c.iteration_no.get())),
            str_entry("unit_id", c.unit_id.as_str()),
            str_entry("verification_ref", c.verification_ref.as_str()),
            str_entry("claim", &c.claim),
            ("requirement".to_owned(), c.requirement.to_json()),
            str_entry("model_outcome", c.model_outcome.as_str()),
            str_entry("detail", &c.detail),
            str_entry("runner", &c.runner),
            str_entry("model", &c.model),
            str_entry("prompt_sha256", &c.prompt_sha256),
            str_entry("input_sha256", &c.input_sha256),
            uint_entry("produced_at", c.produced_at.get()),
        ])
        .to_json_text()
    }

    /// Strict decode of a stored or exported document.
    pub fn decode(text: &str) -> Result<Self, JudgmentDocError> {
        let doc = parse_object(text, MODEL_JUDGMENT_OBSERVATION_SCHEMA, OBSERVATION_FIELDS)?;
        let requirement = RequirementDoc::from_json(doc.get("requirement").ok_or(
            JudgmentDocError::MissingField {
                field: "requirement",
            },
        )?)
        .map_err(|err| JudgmentDocError::ValueInvalid {
            field: "requirement",
            detail: err.to_string(),
        })?;
        let outcome_token = string_field(&doc, "model_outcome")?;
        let model_outcome =
            ModelOutcome::parse(outcome_token).ok_or_else(|| JudgmentDocError::ValueInvalid {
                field: "model_outcome",
                detail: format!("{outcome_token:?} is not PASS, FAIL, INCONCLUSIVE or ERROR"),
            })?;
        let iteration = uint_field(&doc, "iteration_no")?;
        let iteration_no = u32::try_from(iteration)
            .ok()
            .and_then(|n| IterationNo::new(n).ok())
            .ok_or_else(|| JudgmentDocError::ValueInvalid {
                field: "iteration_no",
                detail: "must be a positive 32-bit iteration".to_owned(),
            })?;
        Self::new(ModelJudgmentObservationContent {
            observation_id: string_field(&doc, "observation_id")?.to_owned(),
            run_id: RunId::new(string_field(&doc, "run_id")?)
                .map_err(|err| invalid("run_id", err))?,
            iteration_no,
            unit_id: UnitId::new(string_field(&doc, "unit_id")?)
                .map_err(|err| invalid("unit_id", err))?,
            verification_ref: VerificationRef::new(string_field(&doc, "verification_ref")?)
                .map_err(|err| invalid("verification_ref", err))?,
            claim: string_field(&doc, "claim")?.to_owned(),
            requirement,
            model_outcome,
            detail: string_field(&doc, "detail")?.to_owned(),
            runner: string_field(&doc, "runner")?.to_owned(),
            model: string_field(&doc, "model")?.to_owned(),
            prompt_sha256: string_field(&doc, "prompt_sha256")?.to_owned(),
            input_sha256: string_field(&doc, "input_sha256")?.to_owned(),
            produced_at: EpochSeconds::new(uint_field(&doc, "produced_at")?),
        })
    }
}

/// The typed `judgment_label@v1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct JudgmentLabelDoc {
    observation_id: String,
    truth: Truth,
    label_source: String,
    labelled_by: String,
    labelled_at: EpochSeconds,
    note: Option<String>,
}

impl JudgmentLabelDoc {
    /// The automatic label a deterministic rung's decided PASS/FAIL gives
    /// its shadow observation: `label_source = "deterministic:<instrument>"`.
    pub fn deterministic(
        observation_id: &str,
        truth: Truth,
        instrument: &str,
        labelled_at: EpochSeconds,
    ) -> Result<Self, JudgmentDocError> {
        plain_token("instrument", instrument)?;
        Self::build(
            observation_id,
            truth,
            format!("{DETERMINISTIC_LABEL_PREFIX}{instrument}"),
            instrument.to_owned(),
            labelled_at,
            None,
        )
    }

    /// The owner's label, written by `gauntlet label`.
    pub fn owner(
        observation_id: &str,
        truth: Truth,
        labelled_by: &str,
        labelled_at: EpochSeconds,
        note: Option<String>,
    ) -> Result<Self, JudgmentDocError> {
        Self::build(
            observation_id,
            truth,
            OWNER_LABEL_SOURCE.to_owned(),
            labelled_by.to_owned(),
            labelled_at,
            note,
        )
    }

    fn build(
        observation_id: &str,
        truth: Truth,
        label_source: String,
        labelled_by: String,
        labelled_at: EpochSeconds,
        note: Option<String>,
    ) -> Result<Self, JudgmentDocError> {
        plain_token("observation_id", observation_id)?;
        plain_token("label_source", &label_source)?;
        plain_token("labelled_by", &labelled_by)?;
        Ok(Self {
            observation_id: observation_id.to_owned(),
            truth,
            label_source,
            labelled_by,
            labelled_at,
            note,
        })
    }

    pub fn observation_id(&self) -> &str {
        &self.observation_id
    }

    pub fn truth(&self) -> Truth {
        self.truth
    }

    pub fn label_source(&self) -> &str {
        &self.label_source
    }

    pub fn labelled_by(&self) -> &str {
        &self.labelled_by
    }

    pub fn labelled_at(&self) -> EpochSeconds {
        self.labelled_at
    }

    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub fn to_json(&self) -> String {
        JsonValue::Object(vec![
            str_entry("schema", JUDGMENT_LABEL_SCHEMA),
            str_entry("observation_id", &self.observation_id),
            str_entry("truth", self.truth.as_str()),
            str_entry("label_source", &self.label_source),
            str_entry("labelled_by", &self.labelled_by),
            uint_entry("labelled_at", self.labelled_at.get()),
            (
                "note".to_owned(),
                self.note
                    .as_ref()
                    .map_or(JsonValue::Null, |note| JsonValue::Str(note.clone())),
            ),
        ])
        .to_json_text()
    }

    pub fn decode(text: &str) -> Result<Self, JudgmentDocError> {
        let doc = parse_object(text, JUDGMENT_LABEL_SCHEMA, LABEL_FIELDS)?;
        let truth_token = string_field(&doc, "truth")?;
        let truth = Truth::parse(truth_token).ok_or_else(|| JudgmentDocError::ValueInvalid {
            field: "truth",
            detail: format!("{truth_token:?} is not PASS or FAIL"),
        })?;
        let note = match doc.get("note") {
            Some(JsonValue::Null) => None,
            Some(JsonValue::Str(note)) => Some(note.clone()),
            Some(_) => {
                return Err(JudgmentDocError::TypeInvalid {
                    field: "note",
                    expected: "null or a string",
                });
            }
            None => return Err(JudgmentDocError::MissingField { field: "note" }),
        };
        Self::build(
            string_field(&doc, "observation_id")?,
            truth,
            string_field(&doc, "label_source")?.to_owned(),
            string_field(&doc, "labelled_by")?.to_owned(),
            EpochSeconds::new(uint_field(&doc, "labelled_at")?),
            note,
        )
    }
}

fn str_entry(key: &str, value: &str) -> (String, JsonValue) {
    (key.to_owned(), JsonValue::Str(value.to_owned()))
}

fn uint_entry(key: &str, value: u64) -> (String, JsonValue) {
    (key.to_owned(), JsonValue::Number(JsonNumber::Uint(value)))
}

fn invalid(field: &'static str, source: impl fmt::Display) -> JudgmentDocError {
    JudgmentDocError::ValueInvalid {
        field,
        detail: source.to_string(),
    }
}

fn parse_object(text: &str, schema: &str, known: &[&str]) -> Result<JsonValue, JudgmentDocError> {
    let doc = json::parse(text).map_err(|err| JudgmentDocError::Json(err.to_string()))?;
    let JsonValue::Object(_) = &doc else {
        return Err(JudgmentDocError::TypeInvalid {
            field: "<root>",
            expected: "an object",
        });
    };
    for key in doc.keys() {
        if !known.contains(&key.as_str()) {
            return Err(JudgmentDocError::UnknownField { field: key });
        }
    }
    let found = string_field(&doc, "schema")?;
    if found != schema {
        return Err(JudgmentDocError::SchemaUnsupported {
            found: found.to_owned(),
        });
    }
    Ok(doc)
}

fn string_field<'a>(doc: &'a JsonValue, field: &'static str) -> Result<&'a str, JudgmentDocError> {
    match doc.get(field) {
        Some(JsonValue::Str(value)) => Ok(value),
        Some(_) => Err(JudgmentDocError::TypeInvalid {
            field,
            expected: "a string",
        }),
        None => Err(JudgmentDocError::MissingField { field }),
    }
}

fn uint_field(doc: &JsonValue, field: &'static str) -> Result<u64, JudgmentDocError> {
    match doc.get(field) {
        Some(JsonValue::Number(JsonNumber::Uint(value))) => Ok(*value),
        Some(_) => Err(JudgmentDocError::TypeInvalid {
            field,
            expected: "a non-negative integer",
        }),
        None => Err(JudgmentDocError::MissingField { field }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gauntlet_domain::{EvidenceKind, EvidenceLocator, Producer};

    fn observation(detail: &str) -> ModelJudgmentObservationDoc {
        ModelJudgmentObservationDoc::new(ModelJudgmentObservationContent {
            observation_id: "mjo-0001".to_owned(),
            run_id: RunId::new("01ARZ3NDEKTSV4RRFFQ69G5FAV").expect("run"),
            iteration_no: IterationNo::new(2).expect("iteration"),
            unit_id: UnitId::new("AK-001").expect("unit"),
            verification_ref: VerificationRef::new("vrf-0001").expect("ref"),
            claim: "the report \"passes\"\nline two".to_owned(),
            requirement: RequirementDoc::new(
                EvidenceKind::TestReport,
                EvidenceLocator::new("fixture-report-locator").expect("locator"),
                Producer::Instrument,
            ),
            model_outcome: ModelOutcome::Inconclusive,
            detail: detail.to_owned(),
            runner: "runner-one".to_owned(),
            model: "unspecified".to_owned(),
            prompt_sha256: "a".repeat(64),
            input_sha256: "b".repeat(64),
            produced_at: EpochSeconds::new(1_700_000_000),
        })
        .expect("valid observation")
    }

    #[test]
    fn an_observation_round_trips_through_its_canonical_json() {
        let doc = observation("the evidence is thin; unicode é ok");
        let text = doc.to_json();
        assert!(text.starts_with("{\"schema\":\"model_judgment_observation@v1\""));
        assert_eq!(
            ModelJudgmentObservationDoc::decode(&text).expect("decodes"),
            doc
        );
    }

    #[test]
    fn an_observation_decode_rejects_unknown_fields_and_wrong_schema() {
        let text = observation("d").to_json();
        let extra = text.replacen('{', "{\"extra\":1,", 1);
        assert!(matches!(
            ModelJudgmentObservationDoc::decode(&extra),
            Err(JudgmentDocError::UnknownField { .. })
        ));
        let wrong = text.replace("model_judgment_observation@v1", "verification_record@v1");
        assert!(matches!(
            ModelJudgmentObservationDoc::decode(&wrong),
            Err(JudgmentDocError::SchemaUnsupported { .. })
        ));
    }

    #[test]
    fn an_observation_with_a_malformed_digest_is_refused() {
        let text = observation("d")
            .to_json()
            .replace(&"a".repeat(64), "not-a-digest");
        assert!(matches!(
            ModelJudgmentObservationDoc::decode(&text),
            Err(JudgmentDocError::ValueInvalid {
                field: "prompt_sha256",
                ..
            })
        ));
    }

    #[test]
    fn the_detail_cap_cuts_at_a_character_boundary_and_says_so() {
        let long = "é".repeat(MODEL_JUDGMENT_DETAIL_CAP);
        let capped = cap_detail(&long);
        assert!(capped.ends_with(DETAIL_TRUNCATION_MARK));
        assert!(capped.len() <= MODEL_JUDGMENT_DETAIL_CAP + DETAIL_TRUNCATION_MARK.len());
        assert_eq!(cap_detail("short"), "short");
        // A capped detail is admissible; an uncapped one is not.
        assert!(ModelJudgmentObservationDoc::new(observation(&capped).content().clone()).is_ok());
        let mut over = observation("x").content().clone();
        over.detail = long;
        assert!(ModelJudgmentObservationDoc::new(over).is_err());
    }

    #[test]
    fn cap_detail_replaces_nul_so_the_payload_survives_a_jsonb_cast() {
        let capped = cap_detail("bad\0rationale\0");
        assert!(!capped.contains('\0'));
        assert_eq!(capped, "bad\u{FFFD}rationale\u{FFFD}");
    }

    #[test]
    fn labels_round_trip_and_carry_only_pass_or_fail() {
        let auto = JudgmentLabelDoc::deterministic(
            "mjo-0001",
            Truth::Fail,
            "fixture-instrument",
            EpochSeconds::new(5),
        )
        .expect("label");
        assert_eq!(auto.label_source(), "deterministic:fixture-instrument");
        assert_eq!(
            JudgmentLabelDoc::decode(&auto.to_json()).expect("decodes"),
            auto
        );
        let owner = JudgmentLabelDoc::owner(
            "mjo-0001",
            Truth::Pass,
            "owner-name",
            EpochSeconds::new(6),
            Some("checked by hand".to_owned()),
        )
        .expect("label");
        assert_eq!(owner.label_source(), "owner");
        assert_eq!(
            JudgmentLabelDoc::decode(&owner.to_json()).expect("decodes"),
            owner
        );
        // INCONCLUSIVE is not a truth.
        assert_eq!(Truth::from_outcome(Outcome::Inconclusive), None);
        assert_eq!(Truth::from_outcome(Outcome::Pass), Some(Truth::Pass));
        let inconclusive = auto.to_json().replace("\"FAIL\"", "\"INCONCLUSIVE\"");
        assert!(matches!(
            JudgmentLabelDoc::decode(&inconclusive),
            Err(JudgmentDocError::ValueInvalid { field: "truth", .. })
        ));
    }
}
