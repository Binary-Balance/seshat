# Seshat 0.20.4 and 0.20.5 assessment results

The 1,404 paired reports contain 5,120 operator mutation outcomes and 671
pseudo-testing outcomes. All 5,791 verdicts and counted-kill flags match.
All 865 full reports retain the same source assessments, selection states
and completion states. Of those reports, 481 are complete and 384 remain
incomplete. The intended differences are one more `tsc` job in most
reports, two added Jest timeout cases and one added Node selection case.

## Typecheck jobs

In 0.20.4 the compiler findings program stood in for a setup's `tsc`
command whenever it found no errors. In 0.20.5 it does so only for a
command that holds nothing but `--noEmit` and a project argument
([#413](https://github.com/Binary-Balance/seshat/issues/413)). Most proof
fixtures write an inline command with further options, so `tsc` now runs
for them.

- In 565 of the 865 full reports, 824 setups changed from
  `reusedFrom: "compilerStrictness"` to a `tsc` job. Every such job
  exited 0 without a timeout, cancellation or truncated output.
- In the 546 of those reports without an injected failure, `jobsAttempted`
  rose by exactly the number of setups that lost the reuse: one in 322
  reports, two in 208 and three in 16. The other 19 are covered under
  [other differences](#other-differences).
- The boolean, optional and statement operator proofs retain a job total
  without setup rows. All 387 of those totals rose by one.
- 294 stderr records gained the progress line of the new job, 318 lines
  in all.
- The other 300 full reports kept their reuse decisions and job counts.
  Of the 975 reused typechecks in the paired 0.20.4 reports, 151 remain
  reused in 0.20.5.

The number of jobs agreed with the recorded components in every full
report on both sides.

## Added cases

- The plain Jest proof gained two reports, retained for macOS ARM64 with
  the latest Node 24. A `beforeAll` error that only resembles Jest's
  timeout message is an `execution-error` with `countTimeoutsAsKilled`
  off and on. A real hook timeout in the same run stays `timed-out` and
  counts as a kill only when the setting is on
  ([#414](https://github.com/Binary-Balance/seshat/issues/414)). Both
  reports are incomplete, as an execution error requires.
- The selection proof gained the Node `fork-worker` case on Linux x64 and
  macOS ARM64. A worker thread started in a forked process makes the setup
  use full test commands. The case completed and agreed with its full
  command on the verdicts and the 20% score
  ([#429](https://github.com/Binary-Balance/seshat/issues/429)).

All other paired selection summaries matched. Across all 1,072 paired
supplementary cases, the only differences were 45 error messages naming
the new version and four changed binary hashes. Of those messages, 36
report a missing native package and nine a mismatched native payload.

## Other differences

All 849 CLI statuses and 981 numeric process statuses matched. The
differences in the other 45 changed stderr records were confined to
digits.

Injected source failures can race a worker starting its next job. In these
19 reports, 11 setup states differed between `not-run` and
`execution-error`. Each report lost two reuses, and the job count rose by
one in six reports, two in eight and three in five. Three cancelled
Windows child exits differed between `1` and `-1073741510`. Across
reports, 164 receipt file numbers changed, 88 of them in receipt error
tests. Temporary paths, diagnostic text and the order of the slowest
executions also varied. The comparison retains these differences.

## Evidence and limits

The [0.20.4 audit](../releases/0.20.4-audit.md) identifies build
`d089e0a92a7824ad8d00e30932b19028cb4e99a8` from
[#431](https://github.com/Binary-Balance/seshat/pull/431). The
[0.20.5 audit](../releases/0.20.5-audit.md) identifies build
`9cc3480a05d18adc73cf4d73ae4cf9f8493a1ae9` from
[#447](https://github.com/Binary-Balance/seshat/pull/447).

The [artifact checks](second-review-release-artifacts.json) verified 20
GitHub artifact ZIP digests and the bytes of 300 JSON files. The 10
baseline artifacts and member hashes match the candidate from the
[previous comparison](assessment-release-verdicts.md). The
[comparison data](second-review-release-verdicts.json) records revisions,
changed proofs, individual differences, measurements and script hashes.
The fixture sources and operator fixture hashes match; in the fixture
directories only two example READMEs changed. Of the 16 report generators
the comparator tracks, the CLI and parallel proofs changed, both for the
extra `tsc` job. Other proof scripts changed too, including the Jest and
selection proofs that added cases.

The retained reports do not exercise every fix. They hold no case for
pseudo-testing a function with no retained statements
([#415](https://github.com/Binary-Balance/seshat/issues/415)), a module
that declares `Number` under switching
([#417](https://github.com/Binary-Balance/seshat/issues/417)) or
`eval?.()` ([#418](https://github.com/Binary-Balance/seshat/issues/418)).
They show #413 only through the extra job, not through a failing `tsc`.
The two Node cases that refuse a worker thread are asserted by the
selection proof but are not retained as comparisons. Each of these is
covered by the tests and proofs of its pull request, which passed in the
package checks for this build.

The local comparison scripts are retained in the release workspace under
`work/release-0.20.5/verdict-comparison/`. They are the 0.20.4 scripts
with these changes:

- The verifier and comparator name the new versions, builds and previous
  comparison.
- The comparator accepts the two changed example READMEs, the nine
  commits since the 0.20.4 tag that changed proofs, examples or
  workflows, and the two changed generators. Its continuity check counts
  the six cases the previous comparison added as part of the 0.20.4 side.
  It records how many setups reuse the typecheck in each paired full
  report.
- The final check drops the score and subtest rules of the previous
  release. It adds rules for the `tsc` job fields, the job counts, the
  reuse totals, the progress line and the added cases, and asserts the
  main totals given above. It classifies each difference it walks in the
  paired reports and fails on a path no rule covers. It does not check
  every field of an added case. The rules kept from 0.20.4 for diagnostic
  text, temporary paths and the order of the slowest executions accept
  any replacement value at those paths.

The other statements in this note are results read from the data and
the proofs, not assertions of these scripts.

These are occurrences in retained CI output. Some Alpine reports occur
both on their own and in summaries. No fixtures were rerun for this
comparison. Browser results are recorded in the
[release notes](../releases/0.20.5.md).
