# Seshat 0.20.5 and 0.20.6 assessment results

All 5,128 operator mutation outcomes and 675 pseudo-testing outcomes kept
the same verdicts. All 5,761 recorded `countedAsKilled` flags matched.
The Node load failure proof omitted that field for the other 42 outcomes
in both builds.

All 1,406 report pairs had the same assessment summaries. The 867 full
report pairs had identical source assessments and setup selection states.
In both builds, 481 full reports were complete and 386 were incomplete.

## Job counts and other differences

The full reports recorded 7,415 attempted jobs in 0.20.5 and 7,413 in
0.20.6. All totals agreed with their component counts. Worker and prepared
baseline counts matched across the two builds.

Only the [parallel proof](../../benchmarks/proofs/parallel.mjs) cases that
deliberately corrupt a source file changed the totals. A worker can start
another job before the failure stops the run. Two reports gained one job
and four lost one. Across nine reports, 12 individual setup results
changed between `not-run` and `execution-error`. The affected assessments
stayed incomplete and the mutation scores stayed unavailable.

One cancelled Windows child exited with `1` instead of `-1073741510`.
The parent still reported cancellation. In 48 evidence errors only the
capture number changed. Other differences included diagnostic text,
temporary paths and the order of the slowest executions.

All 849 CLI status pairs and 981 process status pairs agreed on status.
In 325 process records, stderr differed only in digits. Of 1,076 paired
supplementary cases, 45 named the new version in an error message and
four recorded a new binary hash. Two of those four also recorded a
different Linux kernel version.

## Checks with the candidate binary

The Linux x64 binary extracted from the audited archive reported 0.20.6.
Its SHA-256 matched the audit. Separate runs used copies of the
[Node example](../../examples/node) with these changes.

- With an empty coverage object, both a whole-function Istanbul hint
  and a hint on the only statement gave `unknown`, a null CRAP score
  and one `no coverage reports` diagnostic. Both runs exited 2.
- A recursive function scored 1 for cognitive complexity with
  `eval!('0')` or `(eval as any)('0')` in its file and 2 with
  `(eval as any)?.('0')`.
- With only comparison mutations enabled, module bindings for
  `globalThis` and `Error` each stopped switching before any prepared
  baseline or mutation job ran. Both runs exited 2 without a score
  and recommended source replacement. Replacement ran four jobs and
  scored 75% in both cases. With both names local to a function,
  switching and replacement each ran four mutation jobs and scored 75%.

## Evidence and limits

The [0.20.5 audit](../releases/0.20.5-audit.md) identifies build
`9cc3480a05d18adc73cf4d73ae4cf9f8493a1ae9` from
[#447](https://github.com/Binary-Balance/seshat/pull/447).
The [0.20.6 audit](../releases/0.20.6-audit.md) identifies build
`c1d1edb8a757c1692575bf7dde879ab15f34dfd3` from
[#456](https://github.com/Binary-Balance/seshat/pull/456).

The [artifact checks](maintenance-release-artifacts.json) verified 20
GitHub artifact ZIP digests and matched 300 JSON files byte for byte.
The 10 baseline artifacts match the candidate artifacts from the
[previous comparison](second-review-release-verdicts.md). The fixture
sources, operator fixture hashes and 16 tracked report generators match
across both builds.

The [comparison data](maintenance-release-verdicts.json) retains job
counts, phase timings, changed fields and the rules for matching records.
The comparison checks outcome identities and flags separately from
timings. It retains differences in diagnostic text, paths and ranked
executions without requiring those values to match. Some Alpine results
appear both separately and in summaries, so the counts describe retained
occurrences. The separate Linux x64 checks above are outside these counts.
