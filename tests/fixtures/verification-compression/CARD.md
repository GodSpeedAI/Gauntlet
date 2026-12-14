# Verification compression card: one judgment replaced by a check (SEA-Forge#173)

Claim scope: ONE judgment only. "Does the unit's source artifact declare the versioned marker
constants its claim names?" (Gauntlet shadow model verdict on a `test_report` claim). Nothing here
speaks to any other judgment, claim kind or model.

## Evidence (recorded, not asserted)
- 9 planted cases (`manifest.json`), frozen in 59e488a before the check existed. Truth is by
  construction (`truth_rule`), never from the judge, the declared check or `gauntlet label`.
  `label_source` = `planted:verification-compression`; the store has no non-owner label path, so
  planted truth lives in the manifest and `observations.json`.
- 32 shadow observations, 10 truth PASS and 22 truth FAIL, judge Claude Haiku (`claude-haiku-5-5`),
  recorded through the FIXED shadow path (below) with the stock `gauntlet-claude-judge` wrapper and
  Gauntlet built from this branch. `judgments.json` is `gauntlet judgments --json`.
- An earlier run (stock 0.1.4 verifier, scratch shim) is superseded: the stock verifier received an
  empty workspace, no unit id and no result format, so every verdict was ERROR or INCONCLUSIVE.

## Defect 1 fixed: the shadow judge had no context (`verify/ladder.rs`)
`ModelRung::judge_document` dispatched the verifier into a fixed empty workspace
(`verifier-evidence`) with a constant one-line prompt and a context envelope without the unit id.
Now: the judge is dispatched into the completion's own unit workspace (`ModelShadow::judge_at`,
leaf of `GovernedVerification.workspace`), the envelope carries `unit_id`, and the prompt
(`verifier_prompt`) carries the unit, claim, requirement, evidence locator and a pre-filled
`role_result@v1` / `verification_record@v1` document, so the model supplies only `outcome` and
`detail`. Tests: `the_shadow_judge_is_dispatched_into_the_unit_workspace_with_the_full_instructions`
(asserts workspace, permission ref, prompt contents, and that the filled template decodes under the
strict codec) and the fallback test. Limit: read-only is the `perm-verify-readonly` ref plus the
wrapper's Read/Write tool set; no OS-level read-only mount is added.

## Defect 2 diagnosed, by design: the declared check falsely accepts 20 of 22 FAIL cases
The deciding instrument is the `test-report` rung (`gauntlet-verify-test-report`), which faithfully
decides the report `tests/fixtures/baseline/gadget-task/scripts/check.sh` writes. That script greps
the added marker only, as a substring, so a commented-out marker or a dropped preserved marker still
reports `failures:0` (`check.sh:62`, `elif grep -q -- "$marker" "$source"`; the header comment
lines 11-17 declare the incompleteness deliberate: it is the baseline harness's measured variable).
Not changed: fixing it would change the fixture other tests measure against. The new check is the
stricter replacement for this judgment, not for the fixture script.

## Result (`observations.json`, asserted by `verify::claim_tokens` tests)
| Verdict source | decided | correct | false acceptances | false rejections |
|---|---|---|---|---|
| Recorded Haiku judgment (fixed path) | 10 of 32 (all FAIL) | 10 | 0 | 0 |
| Declared deterministic check (instrument label) | 32 of 32 | 12 | 20 | 0 |
| New check `check_claim_tokens` | 32 of 32 | 32 | 0 | 0 |

The other 22 judgment verdicts are INCONCLUSIVE: the judge reads the evidence report, which names no
marker, and mostly declines to open the source. Its PASS count is 0 of 10 truth-PASS cases.

## Decision
Accept the check for this judgment: false acceptances 0 <= 0, and the judgment now decides (10 of
32) so the comparison is not vacuous; the check additionally decides the 22 the judgment cannot.
Caveats: the judge is conservative rather than wrong (a prompt that tells it to read the source
would be a separate pre-registered experiment, not tuned on this set); planted truth is
agent-authored; the check is not yet wired into the ladder as a rung (unresolved claims would fall
through to the judgment).

## Wired as a ladder veto (scoped), end-to-end result
`verify::claim_tokens::ClaimTokenVerifier` is `RungKind::ClaimTokens` at §14.2 position 0, ahead
of rungs 1-4 but is NOT a rung: `Ladder::with_veto`, composed in `composed_ladder` only when `verification.claim_token_veto: true` (off by default;
the 32-case run enables it). It is consulted
before the rungs and only a FAIL it returns is honoured; a decline or error is ignored, so it never
changes what an undecidable claim yields. For a positive declaration claim (declares/carries/
preserves/adds, no negation or relation words) that names versioned marker tokens, with the declared
evidence present and a complete scan of the Rust sources under `src/`, it decides FAIL when a named
marker is missing or not live in code. Scanner limits (raw strings, char literals, raw identifiers,
Unicode identifiers, unterminated constructs, size/depth/count caps) all resolve to a decline, never
a FAIL. A pass or any other claim leaves the declared check, then the judgment, in charge.

Scope statement: this covers the single judgment "does the source declare the versioned marker
constants the claim names". It does not generalize to other claim kinds, languages or instruments.

End-to-end, the same 32 planted cases re-run through the composed ladder with the veto in place
(`observations.json`; `instrument_label` is the decided record Gauntlet stored):

| Truth | decided by | outcome | count |
|---|---|---|---|
| FAIL | claim-token veto | FAIL | 22 |
| PASS | declared test-report rung | PASS | 10 |

False acceptances 0 of 22 (was 20 with the declared check alone), false rejections 0 of 10, and
all 10 truth-PASS cases are still decided by the existing rung. The Haiku shadow judgment on the
same runs decided 7 of 32 (6 FAIL, correct; 1 FAIL on a truth-PASS case, wrong, recorded only and
never settled; 1 ERROR from the shadow window, 24 INCONCLUSIVE). The shadow never decides, so that
wrong FAIL changed nothing; it is reported, not hidden. Tests: the veto decides FAIL ahead of the
declared check; a pass or decline falls through to it; out-of-scope claims are untouched; an
undecided claim still reaches the model when no other rung decides it.
Caveats: planted truth is agent-authored; the veto reads Rust sources under `src/` only.
