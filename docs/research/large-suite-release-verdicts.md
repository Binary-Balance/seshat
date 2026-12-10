# 0.20.1 → 0.20.2 native verdict comparison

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
The 0.20.1 side is the same 10 artifacts, with the same member
hashes, that the [previous comparison](review-release-verdicts.md) verified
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

Baseline direct build head: `ed72431637f595e86298b269fef400ad5d593a7c`
([PR #386](https://github.com/Binary-Balance/seshat/pull/386)).
Candidate direct build head: `03668a1f2c20e376997dcf3f504e0d21b404de80`
([PR #391](https://github.com/Binary-Balance/seshat/pull/391)).
Exact source revisions, Git object IDs, artifact IDs/digests and member hashes
are in [comparison JSON](large-suite-release-verdicts.json) and
[artifact verification](large-suite-release-artifacts.json).

## Where the tests each job ran are recorded

This is the one difference that maps to the [release notes](../releases/0.20.2.md).
0.20.1 held `testFiles`, `tests` and `fileCoverage` in every job's runner
`report`. 0.20.2 holds them as `testEvidence`, beside `report`, on a setup's
`baseline` and `coverage` rows and on an unconfirmed selected attempt
([#389](https://github.com/Binary-Balance/seshat/pull/389)).

To compare like with like, the comparator rewrites the 0.20.1 fields into the
0.20.2 shape where 0.20.2 keeps them, and removes them elsewhere:

- **Same tests where both keep them.** 1,766 baseline and coverage rows hold
  `testEvidence` in 0.20.2. Every one equals the rewritten 0.20.1 row: the same
  test files, the same executed test names, and the same sources each file
  ran. Sources a file loaded but never ran are left out on both sides, as
  0.20.2 leaves them out.
- **No longer repeated.** 6,659 other 0.20.1 rows held the fields: mutant jobs,
  worker baselines and proof-session jobs. 0.20.2 holds none there, by design.
- **Not read when unused.** 292 baseline and coverage rows in
  142 reports held the fields in 0.20.1 and hold no `testEvidence` in
  0.20.2. Every one is in a report whose selection is `not-requested`: a
  `crap` run, which selects nothing.
- **Reason on an unconfirmed attempt.** 1 selected attempt that recorded no
  tests now has `testEvidenceError: "missing-test-files"`. Its full rerun and
  verdict are unchanged.

No fixture here has enough tests to pass the old 16 KiB limit, so none changes
from `unavailable` to `available`. That behaviour is shown by the two `large`
cases below and by the unit and adapter tests in #389.

## Other observed differences

None is a verdict, score, completion-state or source-assessment difference.

- **New proof case.** `jest-node-selection.json` gains `node/large` and
  `jest/large`: 3,000 tests in one file that loads 200 assessed sources. Both
  report matching verdicts with and without selection. The case was added in
  the middle of the list, so cases are paired by runner and name.
- **Injected faults, which vary by design.** 13 setup states change
  between `not-run` and `execution-error` in injected source-corruption cases,
  where the corruption races with other workers; 9 report occurrences
  change total jobs by one. Overall verdicts and incomplete states match.
- **Receipt numbering and Windows exits.** 64 execution-state differences
  are missing-receipt filename numbering, 64 of them in injected
  receipt-error cases. 5 cancelled Windows child exits differ between
  `-1073741510` and `1`; cancellation flags match.
- **Node patch release.** The macOS ARM64 latest-Node job asks for the latest
  Node 24.x in both builds and ran 24.24.0 instead of 24.23.0.
  622 recorded Node version fields differ, all in that job.
- **Diagnostic text.** Timing-ranked diagnostics, runner diagnostic text and
  temporary paths differ. Their exact portable values remain visible. No
  diagnostic-string equivalence is inferred from matching verdicts.
- **Build identity.** 45 expected missing-package errors reflect
  0.20.1 → 0.20.2; 4 supervision binary hashes,
  1 host kernel value and 2 host Python patch versions differ. All
  325 process-summary differences are stderr text that differs only in
  digits, except that 16 also print a different number of mutation
  progress updates. Those are capped at four a second, so their number follows
  the run's timing; the runs differ in speed between runner images. No shared
  numeric process status changes.

All 849 shared CLI statuses and 981 shared
numeric process statuses match. Worker/prepared-baseline job counts match;
total-job arithmetic passes for all 865 full reports.
Cancellation summaries and operator fixture hashes match.

## Source binding

Artifact names, JSON member names, report pointers and scenario lists are the
same, apart from the two added cases. The latest Node version directory and
the random suffixes of Alpine raw-result directories are paired by role.

Every fixture is an unchanged Git object. Of the 16 proof generators,
2 changed, `cli.mjs` and `test-selection.mjs`, both in #389.
`jest-node-selection.mjs` also changed in #389. It is not in that list, but it
writes `jest-node-selection.json`, which this comparison reads. Each of the
8 changed proof, example and workflow paths traces only to the
3 listed commits, recorded per path in `fixtureSourceVerification`.

## Reproduce and limits

The scripts are in the main checkout's ignored work directory, under
`work/release-0.20.2/verdict-comparison/`. Run them from the release checkout.
`run.py` keeps each log and the run record that the renderer reads.

```sh
scripts=<main checkout>/work/release-0.20.2/verdict-comparison
python3 -I "$scripts/run.py" verify_artifacts.py verification.log verification-run.json
python3 -I "$scripts/run.py" compare.py comparison.log comparison-run.json
python3 -I "$scripts/render.py"
```

The scripts are the 0.20.1 ones with these changes.

- Added: the test-evidence rewrite described above, with a self-check, and a
  record of each setup's selection state. The renderer requires every
  0.20.1-only evidence row to sit in a `not-requested` report, and no
  selection state to change.
- Added: `jest-node-selection.json` cases are paired by runner and name. The
  only added cases must be the two `large` ones, with matching verdicts.
- Tightened: fixtures must all be identical Git objects, and the changed
  generators must be exactly the two named above.
- Removed: the workspaces-example and adapter-source-line guards, which
  described 0.20.0 → 0.20.1 changes that no longer occur.
- Relaxed: a host Python patch version may differ, as the kernel may. Stderr
  may differ in the number of throttled progress updates as well as in
  digits; every other line must still match.
- Updated: versions, build heads, the release tag and the explained commits.

The JSON retains every measured job/timing value and verifier/comparator/report
script hashes. Verification took 10.098s;
the final comparison took 8.206s.
These are analysis-command durations, not product performance measurements.
No browser defaults or verdict differences are removed. This checks retained
CI fixture executions without rerunning fixtures and cannot establish behavior
for every consuming project or a speed guarantee. Matching verdicts show no
regression on these fixtures.
