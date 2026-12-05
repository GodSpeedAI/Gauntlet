# IN-FLIGHT: model-rung shadow verdicts with ground-truth labels (issue #46)

Branch `feat/46-model-shadow-labels` (from origin/main ab1e06b). Updated 2026-12-05T04:06:00Z.

## Scope
Owner-approved persisted-schema additions: two append-only record kinds
(`model_judgment_observation@v1`, `judgment_label@v1`), one config key
(`verification.model_shadow`, default false), two CLI commands
(`gauntlet label`, `gauntlet judgments`). Existing record kinds unchanged.

## Design (one mechanism)
- The shadow judge (`ModelShadow`, ladder.rs) runs only inside
  `GovernedVerification::verify_claim`, AFTER the ladder decided, and only when
  a deterministic rung decided. Its verdict rides the `VerifiedClaim` as data
  (`shadow_verdict()`); nothing in settlement reads it.
- `ShadowRecorder` (verify/shadow.rs) writes the observation and, from the
  decided record's PASS/FAIL and deterministic instrument, the automatic label.
  The model has no path to a label. `label_owner` is the only other writer.
- Every shadow failure is an `ERROR` observation; a recording failure is pinned
  as forensic evidence and the loop continues.
- Postgres: migration 0006 widens the `records` CHECK and adds partial unique
  indexes (one observation per id, one label per observation).

## Status
- Implemented; remote gates: ports 140 pass, app lib 749 pass, clippy -D warnings clean
  (ports, app, postgres, cli), cli lib 49 + cli_surface 5 pass.
- NOT_RUN (no Postgres on the worker): Postgres store tests incl. the shared
  contract suite case `judgment_records_round_trip` against Postgres,
  `compose_teeth` (needs DB; fails identically without this change).
- Not exercised: a live production runner under the shadow judge (verifier role
  workspace/permission refs against a real runner/sandbox). A failure there
  records `ERROR` observations rather than failing the run.

## Next
Lead: push, CI (runs the DB-backed tests), PR.
