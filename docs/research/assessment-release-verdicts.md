# Seshat 0.20.3 and 0.20.4 assessment results

The 1,404 paired reports contain 5,120 operator mutation outcomes and 671
pseudo-testing outcomes. All 5,791 verdicts and counted-kill flags match.
All 865 full reports retain the same source assessments, selection states
and completion states. Of those reports, 481 are complete and 384 remain
incomplete. The separate test-selection summaries include an intentional
change to Node subtest results.

## Scores

Of the 1,404 report pairs, 223 have a last-digit score change. This includes
16 full reports and 207 individual phase reports. In every case, applying
the two formulas to the same counts reproduced the exact reported values.
The detected count includes timeouts counted as kills. The denominator is
the detected count plus survivors.

| Detected / scored | 0.20.3 (divide first) | 0.20.4 (multiply first) | Reports |
| --- | ---: | ---: | ---: |
| 2 / 3 | 66.66666666666666 | 66.66666666666667 | 27 |
| 5 / 6 | 83.33333333333334 | 83.33333333333333 | 34 |
| 7 / 9 | 77.77777777777779 | 77.77777777777777 | 90 |
| 8 / 12 | 66.66666666666666 | 66.66666666666667 | 18 |
| 10 / 13 | 76.92307692307693 | 76.92307692307692 | 54 |

The [threshold regression](https://github.com/Binary-Balance/seshat/pull/427)
separately checks that 29 of 50 gives exactly 58% and meets a minimum of 58.

## Test selection

The selection proof retains case summaries separately from the full and
phase reports above. It compares the verdicts from the selected test files
with those from the full command.

- In the Linux x64 Node `concurrent` case, one operator mutant and two
  function replacements changed from execution errors to kills. The failed
  subtest now counts as a test failure. Both runs completed with one of five
  operator mutants killed (20%). Previously both withheld the score.
- Six cases were added. Linux x64 ran `ignored` and `ignored-cold` with Node
  and Jest/Expo, and `fork` with Node. macOS ARM64 also retained `fork` with
  Node 24.24.0. Every added case completed and agreed with its full command
  on the verdicts and score.
- All other paired selection summaries matched. Across all 1,066 paired
  supplementary cases, the other differences were 45 missing-package
  messages naming the new version and four changed binary hashes.

## Other differences

All 849 CLI statuses and 981 numeric process statuses matched. The
differences in 295 stderr records were confined to digits. The number of
jobs agreed with the recorded components in every full report.

Injected source failures can race a worker starting its next job. In these
cases, 20 setup states differed between `not-run` and `execution-error`,
and 12 reports differed in job count. Six cancelled Windows child exits
differed between `1` and `-1073741510`. In receipt error tests, 52 file
numbers changed. Temporary paths, diagnostic text and the order of the
slowest executions also varied. The comparison retains these differences.

## Evidence and limits

The [0.20.3 audit](../releases/0.20.3-audit.md) identifies build
`7feb9937937e2109fe4f439acc63e5d9ad7865c2` from
[#397](https://github.com/Binary-Balance/seshat/pull/397). The
[0.20.4 audit](release-notice-audit.md) identifies build
`d089e0a92a7824ad8d00e30932b19028cb4e99a8` from
[#431](https://github.com/Binary-Balance/seshat/pull/431).

The [artifact checks](assessment-release-artifacts.json) verified 20 GitHub
artifact ZIP digests and the bytes of 300 JSON files. The 10 baseline
artifacts and member hashes match the candidate from the
[previous comparison](windows-browser-release-verdicts.md). The
[comparison data](assessment-release-verdicts.json) records revisions, changed
proofs, individual differences, measurements and script hashes. The fixture
directories and operator fixture hashes match. Seven score expectations
changed, and the selection proof and compatibility wrapper added cases.

The local comparison scripts are retained in the release workspace under
`work/release-0.20.4/verdict-comparison/`. The verifier checks artifact
and member hashes. The comparator pairs reports by file and location,
and selection summaries by runner and case name, including those in the
latest-Node directory. The final check recomputes the two scores from the
counts and verifies the expected subtest changes and added cases.

These are occurrences in retained CI output. Some Alpine reports occur
both on their own and in summaries. No fixtures were rerun for this
comparison. Browser results are recorded in the
[release notes](../releases/0.20.4.md).
