# Verification compression card: one judgment replaced by a check (SEA-Forge#173)

Claim scope: this card covers ONE judgment only. "Does the unit's source artifact declare the
versioned marker constants named in its claim?" (Gauntlet shadow model verdict on a
`test_report` claim). It says nothing about any other judgment, claim kind or model.

## Evidence (recorded, not asserted)
- 9 planted cases (`manifest.json`), frozen in commit 59e488a before the check existed.
  Truth is by construction (`truth_rule` in the manifest), never from the judge, the declared
  check or `gauntlet label`. `label_source` is `planted:verification-compression`; the store has
  no non-owner label path, so planted truth lives in the manifest and `observations.json`.
- 32 shadow observations (`judgments.json` = `gauntlet judgments --json`), 10 truth PASS and
  22 truth FAIL, judge = Claude Haiku (`claude-haiku-5-5`) via the scratch wrapper, Gauntlet 0.1.4.
- Honest limits: the recorded judge sees only the test report (stock 0.1.4 gives the verifier an
  empty workspace and a prompt with no result format, so the wrapper stages the report text and
  writes the result document; Haiku decides only the verdict). Truth was authored by the same
  agent that wrote the check's task, so independence from the judge holds, from the check author
  does not.

## Result (`observations.json`, asserted by `verify::claim_tokens` tests)
| Verdict source | decided | false acceptances | false rejections |
|---|---|---|---|
| Recorded Haiku judgment (report only) | 0 of 32 (all INCONCLUSIVE) | 0 | 0 |
| Haiku shown the source too (ledger only, not recorded in Gauntlet) | 27 of 32 | 0 | 0 |
| Declared deterministic check (instrument label) | 32 of 32 | 20 of 22 FAIL cases | 0 |
| New check `check_claim_tokens` | 32 of 32 | 0 | 0 |

## Decision
Accept the check for this judgment: false acceptances 0 <= 0 (the judgment's). It decides every
case; claims it cannot read (no marker token, artifact absent) return `Unresolved` and still go to
the judgment. Caveat: the judgment's 0 comes from deciding nothing, so this is acceptance on
"not worse and strictly more decisive", not a claim that the check beats a capable judge.
Not done: wiring the check into the verification ladder as a rung; the module is pure and tested.
