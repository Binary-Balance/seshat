# 0.20.2 → 0.20.3 native verdict comparison

All **5,791 paired outcome records** retain their verdict and
counted-kill flag: 5,120 mutation and
671 extreme/pseudo-testing records.
All **865 full source arrays** (920 records),
scores and completion states match. 0 verdicts changed;
0 reports were added and 0 removed.
481 full reports are complete and 384 remain incomplete.
No setup's test-selection state changed.

Compared 1,404 report pairs from 10 artifact pairs.
All consumed JSON matched official GitHub artifact ZIP digests and member bytes:
20 ZIPs and 300 JSON members.
The 0.20.2 side is the same 10 artifacts, with the same member
hashes, that the [previous comparison](large-suite-release-verdicts.md) verified
as its candidate. Counts include Alpine raw reports repeated in aggregated
evidence; they describe record occurrences, not independent executions.

| Artifact | Report pairs | Paired outcomes |
| --- | ---: | ---: |
| alpine-prerequisites-arm64 | 283 | 1229 |
| alpine-prerequisites-x64 | 283 | 1229 |
| linux-arm64-package-proof | 96 | 499 |
| linux-x64-package-proof | 181 | 720 |
| macos-arm64-package-proof | 226 | 822 |
| macos-x64-package-proof | 96 | 499 |
| windows-runtime-cli-evidence | 6 | 3 |
| windows-runtime-preflight | 0 | 0 |
| windows-shared-fixture-evidence | 84 | 196 |
| windows-x64-package-proof | 149 | 594 |

Baseline direct build head: `03668a1f2c20e376997dcf3f504e0d21b404de80`
([PR #391](https://github.com/Binary-Balance/seshat/pull/391)).
Candidate direct build head: `7feb9937937e2109fe4f439acc63e5d9ad7865c2`
([PR #397](https://github.com/Binary-Balance/seshat/pull/397)).
Exact source revisions, Git object IDs, artifact IDs/digests and member hashes
are in [comparison JSON](windows-browser-release-verdicts.json) and
[artifact verification](windows-browser-release-artifacts.json).

## What this does and does not show

The two fixes in the [release notes](../releases/0.20.3.md) concern Vitest
browser runs on Windows. Browser evidence comes from the browser proof
workflow and is not among these package-proof artifacts. So this comparison
shows that nothing else changed on the retained fixtures. It is not evidence
for the fixes.

Both builds hold the tests each job ran as `testEvidence`, on the same
1,766 baseline and coverage rows, with the same test files, test names
and sources.

## Observed differences

None is a verdict, score, completion-state or source-assessment difference.

- **Injected faults, which vary by design.** 12 setup states change
  between `not-run` and `execution-error` in injected source-corruption cases,
  where the corruption races with other workers; 10 report occurrences
  change total jobs by one. Overall verdicts and incomplete states match.
- **Receipt numbering and Windows exits.** 68 execution-state differences
  are missing-receipt filename numbering, 68 of them in injected
  receipt-error cases. 5 cancelled Windows child exits differ between
  `-1073741510` and `1`; cancellation flags match.
- **Node patch release.** The macOS ARM64 latest-Node job ran the same Node release in both builds.
- **Diagnostic text.** Timing-ranked diagnostics, runner diagnostic text and
  temporary paths differ. Their exact portable values remain visible. No
  diagnostic-string equivalence is inferred from matching verdicts.
- **Build identity.** 45 expected missing-package errors reflect
  0.20.2 → 0.20.3; 4 supervision binary hashes,
  0 host kernel values and 0 host Python patch versions differ. All
  327 process-summary differences are stderr text that differs only in
  digits, except that 16 also print a different number of mutation
  progress updates. Those are capped at four a second, so their number follows
  the run's timing. No shared numeric process status changes.

All 849 shared CLI statuses and 981 shared
numeric process statuses match. Worker/prepared-baseline job counts match;
total-job arithmetic passes for all 865 full reports.
Cancellation summaries and operator fixture hashes match.

## Source binding

Artifact names, JSON member names, report pointers and scenario lists are the
same. The latest Node version directory and the random suffixes of Alpine
raw-result directories are paired by role.

Every fixture is an unchanged Git object, and so is each of the 16 proof
generators. Each of the 5 changed proof, example and workflow paths traces
only to the 3 listed commits, or to the 0.20.2 release PR's own
changes to the audit generator after its build, recorded per path in
`fixtureSourceVerification`.

## Reproduce and limits

The scripts are in the main checkout's ignored work directory, under
`work/release-0.20.3/verdict-comparison/`. Run them from the release checkout.
`run.py` keeps each log and the run record that the renderer reads.

```sh
scripts=<main checkout>/work/release-0.20.3/verdict-comparison
python3 -I "$scripts/run.py" verify_artifacts.py verification.log verification-run.json
python3 -I "$scripts/run.py" compare.py comparison.log comparison-run.json
python3 -I "$scripts/render.py"
```

The scripts are the 0.20.2 ones with these changes.

- Removed: the rewrite of 0.20.1's receipt fields into `testEvidence`. Both
  sides now hold `testEvidence`, and those old fields are rejected on either
  side. The renderer no longer accepts a `testEvidence` difference; in 0.20.2
  it accepted rows that only 0.20.1 held.
- Tightened: no case may be added or removed, and no proof generator may
  differ. 0.20.2 allowed its two new `large` cases and two changed generators.
- Changed: the count of supplementary case pairs must equal the previous
  comparison's pairs plus the two cases it counted as added.
- Relaxed: the audit generator and its test may differ between the 0.20.2
  build head and the `v0.20.2` tag, because the 0.20.2 release PR changed
  them after its build. No compared artifact comes from them.
- Updated: versions, build heads, the release tag and the explained commits.

The JSON retains every measured job/timing value and verifier/comparator/report
script hashes. Verification took 10.239s;
the final comparison took 7.964s.
These are analysis-command durations, not product performance measurements.
This checks retained CI fixture executions without rerunning fixtures and
cannot establish behavior for every consuming project. Matching verdicts show
no regression on these fixtures.
