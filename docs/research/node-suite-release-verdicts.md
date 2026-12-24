# Seshat 0.20.6 and 0.20.7 assessment results

All 5,128 operator mutation outcomes and 675 pseudo-testing outcomes kept
their verdicts. All 5,761 recorded `countedAsKilled` flags matched. The
[Node load failure proof](../../benchmarks/proofs/node-load-failure.mjs)
omitted that field for the remaining 42 paired outcomes in both builds.

## Node suite registration

The macOS ARM64 run on Node 24.24.0 added two cases for
[#422](https://github.com/Binary-Balance/seshat/issues/422). Each passed
its baseline. Under a mutant, the suite threw before it registered its
first test. The reporter recorded one error and zero failed tests. When
a second file also failed a test, the reporter recorded one error and
one failed test. Both cases gave `execution-error` and a null score.

The audited Linux x64 binary ran against copies of the
[Node example](../../examples/node) with test selection enabled and
disabled. A function returned `true` in the original and `false` under a
boolean mutant. Checking that value during suite registration or in a
suite's `before` hook gave exit 2 and no score. Checking it in a child
test gave exit 0 and a score of 100%. These six runs are separate from
the retained report counts.

## Other differences

All 1,406 paired reports had matching assessment summaries. The 867 full
report pairs had identical source assessments, test selection states and
typecheck reuse. Each version had 481 complete and 386 incomplete full
reports. Worker and prepared baseline job counts matched.

The full reports recorded 7,413 attempted jobs in 0.20.6 and 7,415 in
0.20.7. All totals agreed with their component counts. Only the
[parallel proof](../../benchmarks/proofs/parallel.mjs) cases that corrupt a
source file changed the totals. A worker can start another job before the
failure stops the run. Eight reports gained one job and six lost one.
Across 17 reports, 20 setup results changed between `not-run` and
`execution-error`. The affected runs stayed incomplete with no score.

Three Windows child process exits changed between `1` and `-1073741510`.
Both versions recorded cancellation in all three cases. In 36 evidence
errors only the capture number changed. Other differences included
diagnostic text, temporary paths and the order of the slowest executions.

All 849 CLI status pairs and 981 process status pairs agreed on status.
In 275 process records, stderr differed only in digits. Of 1,076 paired
supplementary cases, 45 named the new version in an error message and
four recorded a new binary hash.

## Evidence and limits

The [0.20.6 audit](../releases/0.20.6-audit.md) identifies build
`c1d1edb8a757c1692575bf7dde879ab15f34dfd3` from
[#456](https://github.com/Binary-Balance/seshat/pull/456).
The [0.20.7 audit](release-notice-audit.md) identifies build
`15d3aaee48e9c7ff81c66a1d94a14d502acf0673` from
[#460](https://github.com/Binary-Balance/seshat/pull/460).

The [artifact checks](node-suite-release-artifacts.json) verified 20 GitHub
artifact ZIP digests and matched 300 JSON files byte for byte. The ten
baseline artifacts match the candidate artifacts from the
[previous comparison](maintenance-release-verdicts.md). Fixture sources
and operator fixture hashes matched. Of the 16 tracked report generators,
only the Node load failure proof changed. Its two new reports are outside
the paired totals.

The [comparison data](node-suite-release-verdicts.json) retains job counts,
phase timings, changed fields and the rules for matching records. Some
Alpine reports appear both separately and in summaries, so these counts
include repeated occurrences.
