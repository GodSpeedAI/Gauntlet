-- Issue #46: shadow model judgments and their ground-truth labels. Additive:
-- two new `records` kinds, `model_judgment_observation` and `judgment_label`.
-- No existing kind, row, or column changes. See
-- crates/gauntlet-ports/src/model_judgment.rs.

ALTER TABLE records DROP CONSTRAINT IF EXISTS records_record_type_check;

ALTER TABLE records ADD CONSTRAINT records_record_type_check CHECK (record_type IN (
    'iteration',
    'role_invocation',
    'reference_version',
    'observation',
    'comparison',
    'verification_record',
    'residual',
    'payment',
    'failure',
    'recovery_event',
    'candidate_revision',
    'promotion_decision',
    'escalation',
    'correction_selection',
    'model_judgment_observation',
    'judgment_label'
));

-- One observation per id and one label per observation, enforced by the
-- database: labels are append-only and a second label is refused atomically.
CREATE UNIQUE INDEX records_model_judgment_observation_once
    ON records ((payload::jsonb ->> 'observation_id'))
    WHERE record_type = 'model_judgment_observation';

CREATE UNIQUE INDEX records_judgment_label_once
    ON records ((payload::jsonb ->> 'observation_id'))
    WHERE record_type = 'judgment_label';
