//! Recording shadow model judgments and their automatic labels (issue #46).
//!
//! [`ShadowRecorder::record`] turns the shadow verdict riding a
//! [`VerifiedClaim`] into one append-only `model_judgment_observation@v1`
//! and, when a deterministic rung decided PASS or FAIL, one automatic
//! `judgment_label@v1` (`deterministic:<instrument>`). The label's truth is
//! read from the decided record, never from the model: the ruler and the
//! evaluator stay separate. An owner label comes only from [`label_owner`].

use std::sync::Arc;

use gauntlet_domain::RunId;
use gauntlet_ports::clock::Clock;
use gauntlet_ports::deadline::Deadline;
use gauntlet_ports::id_generator::IdGenerator;
use gauntlet_ports::model_judgment::{
    JudgmentLabelDoc, ModelJudgmentObservationContent, ModelJudgmentObservationDoc, Truth,
};
use gauntlet_ports::state_store::{StateStore, StateStoreError};

use super::authority::VerifiedClaim;

/// Prefix of a minted observation id (followed by the id generator's ULID).
const OBSERVATION_ID_PREFIX: &str = "mjo-";

/// Why a shadow record could not be written. The caller (the run loop) pins
/// it as forensic evidence and carries on: a shadow failure never changes
/// the run.
#[derive(Debug)]
pub enum ShadowRecordError {
    /// The observation or label document was not well formed.
    Document(String),
    State(StateStoreError),
}

impl core::fmt::Display for ShadowRecordError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Document(detail) => write!(f, "the shadow record was malformed: {detail}"),
            Self::State(error) => write!(f, "the shadow record was not stored: {error}"),
        }
    }
}

impl std::error::Error for ShadowRecordError {}

impl From<StateStoreError> for ShadowRecordError {
    fn from(error: StateStoreError) -> Self {
        Self::State(error)
    }
}

/// Writes shadow observations and their automatic labels.
pub struct ShadowRecorder {
    state: Arc<dyn StateStore>,
    ids: Arc<dyn IdGenerator>,
    clock: Arc<dyn Clock>,
}

impl ShadowRecorder {
    pub fn new(
        state: Arc<dyn StateStore>,
        ids: Arc<dyn IdGenerator>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self { state, ids, clock }
    }

    /// Records the claim's shadow verdict, if it carries one. Returns the
    /// observation id written, or `None` when there was nothing to record.
    pub fn record(
        &self,
        claim: &VerifiedClaim,
        deadline: Deadline,
    ) -> Result<Option<String>, ShadowRecordError> {
        let Some(verdict) = claim.shadow_verdict() else {
            return Ok(None);
        };
        let decided = claim.record();
        let observation_id = format!("{OBSERVATION_ID_PREFIX}{}", self.ids.invocation_id());
        let now = self.clock.now();
        let observation = ModelJudgmentObservationDoc::new(ModelJudgmentObservationContent {
            observation_id: observation_id.clone(),
            run_id: decided.run_id().clone(),
            iteration_no: decided.iteration_no(),
            unit_id: decided.unit_id().clone(),
            verification_ref: decided.verification().clone(),
            claim: decided.claim().to_owned(),
            requirement: decided.requirement().clone(),
            model_outcome: verdict.outcome,
            detail: verdict.detail.clone(),
            runner: verdict.runner.clone(),
            model: verdict.model.clone(),
            prompt_sha256: verdict.prompt_sha256.clone(),
            input_sha256: verdict.input_sha256.clone(),
            produced_at: now,
        })
        .map_err(|error| ShadowRecordError::Document(error.to_string()))?;
        self.state
            .record_model_judgment_observation(&observation, deadline)?;
        // The automatic label: only a deterministic instrument's decided
        // PASS/FAIL is ground truth. INCONCLUSIVE yields no label.
        if decided.instrument().deterministic()
            && let Some(truth) = Truth::from_outcome(decided.outcome())
        {
            let label = JudgmentLabelDoc::deterministic(
                &observation_id,
                truth,
                decided.instrument().name(),
                now,
            )
            .map_err(|error| ShadowRecordError::Document(error.to_string()))?;
            self.state.record_judgment_label(&label, deadline)?;
        }
        Ok(Some(observation_id))
    }
}

/// Why the owner's label was refused.
#[derive(Debug)]
pub enum LabelRefusal {
    /// No recorded observation has this id.
    UnknownObservation {
        observation_id: String,
    },
    /// The observation already carries a label; labels are append-only.
    AlreadyLabelled {
        observation_id: String,
        label_source: String,
        truth: Truth,
    },
    Document(String),
    State(StateStoreError),
}

impl core::fmt::Display for LabelRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnknownObservation { observation_id } => write!(
                f,
                "no judgment observation {observation_id} is recorded (list them with \
                 `gauntlet judgments`)"
            ),
            Self::AlreadyLabelled {
                observation_id,
                label_source,
                truth,
            } => write!(
                f,
                "observation {observation_id} is already labelled {truth} (source \
                 {label_source}); labels are append-only and a second label is refused"
            ),
            Self::Document(detail) => write!(f, "the label was malformed: {detail}"),
            Self::State(error) => write!(f, "the label was not stored: {error}"),
        }
    }
}

impl std::error::Error for LabelRefusal {}

/// Writes the owner's ground-truth label for one observation
/// (`label_source = "owner"`), refusing an unknown observation and a second
/// label. The model rung has no path here.
pub fn label_owner(
    state: &dyn StateStore,
    clock: &dyn Clock,
    observation_id: &str,
    truth: Truth,
    labelled_by: &str,
    note: Option<String>,
    deadline: Deadline,
) -> Result<JudgmentLabelDoc, LabelRefusal> {
    let observations = state
        .model_judgment_observations(None, deadline)
        .map_err(LabelRefusal::State)?;
    if !observations
        .iter()
        .any(|observation| observation.observation_id() == observation_id)
    {
        return Err(LabelRefusal::UnknownObservation {
            observation_id: observation_id.to_owned(),
        });
    }
    let labels = state
        .judgment_labels(None, deadline)
        .map_err(LabelRefusal::State)?;
    if let Some(existing) = labels
        .iter()
        .find(|label| label.observation_id() == observation_id)
    {
        return Err(LabelRefusal::AlreadyLabelled {
            observation_id: observation_id.to_owned(),
            label_source: existing.label_source().to_owned(),
            truth: existing.truth(),
        });
    }
    let label = JudgmentLabelDoc::owner(observation_id, truth, labelled_by, clock.now(), note)
        .map_err(|error| LabelRefusal::Document(error.to_string()))?;
    state
        .record_judgment_label(&label, deadline)
        .map_err(LabelRefusal::State)?;
    Ok(label)
}

/// One observation joined with its label, for listing.
#[derive(Debug, Clone, PartialEq)]
pub struct JudgmentRow {
    pub observation: ModelJudgmentObservationDoc,
    pub label: Option<JudgmentLabelDoc>,
}

/// The observations (one run's, or all), each with its label if any, in
/// record order; `unlabelled_only` keeps exactly those with no label.
pub fn list_judgments(
    state: &dyn StateStore,
    run_id: Option<&RunId>,
    unlabelled_only: bool,
    deadline: Deadline,
) -> Result<Vec<JudgmentRow>, StateStoreError> {
    let observations = state.model_judgment_observations(run_id, deadline)?;
    let labels = state.judgment_labels(run_id, deadline)?;
    Ok(observations
        .into_iter()
        .map(|observation| {
            let label = labels
                .iter()
                .find(|label| label.observation_id() == observation.observation_id())
                .cloned();
            JudgmentRow { observation, label }
        })
        .filter(|row| !unlabelled_only || row.label.is_none())
        .collect())
}
