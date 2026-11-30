# 0.19.0 → 0.20.0 native verdict comparison

All **5,791 paired outcome records** retain their verdict and
counted-kill flag: 5,120 mutation and
671 extreme/pseudo-testing records.
All **865 full source arrays** (920 records),
scores and completion states match. No report or outcome was added or removed.
481 full reports are complete and 384 remain incomplete.

Compared 1,404 report pairs from 10 artifact pairs.
All consumed JSON matched official GitHub artifact ZIP digests and member bytes:
20 ZIPs and 300 JSON members.
Counts include Alpine raw reports repeated in aggregated evidence; they describe
record occurrences, not independent executions.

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

Baseline direct build head: `0996b5401b7ae9cbdb73f8062a317692e8a65711`.
Candidate direct build head: `b9066e16b125b3c196344427f1364c3acb893256`
([PR #318](https://github.com/Binary-Balance/seshat/pull/318)).
Exact source revisions, Git object IDs, artifact IDs/digests and member hashes
are in [comparison JSON](history-release-verdicts.json) and
[artifact verification](history-release-artifacts.json).

## Observed differences

- 11 setup states change between `not-run` and
  `execution-error` in injected source-corruption cases; 11
  report occurrences change total jobs. Overall verdicts and incomplete states
  match. Every state, error, selection and job change remains in JSON.
- 46 execution-state differences are missing-receipt
  filename numbering. 6 cancelled Windows child
  exits change from `-1073741510` to `1`; cancellation flags match.
- Timing-ranked diagnostics, runner diagnostic text and temporary paths differ.
  Their exact portable values remain visible. No diagnostic-string equivalence
  is inferred from matching verdicts.
- 45 expected missing-package errors reflect 0.19.0 →
  0.20.0; 4 supervision binary hashes and
  4 host kernel values differ. All 313
  process-summary differences are stderr text. No shared numeric process status
  changes.

All 849 shared CLI statuses and 981 shared
numeric process statuses match. Worker/prepared-baseline job counts match;
total-job arithmetic passes for all 865 full reports.
Selection and cancellation summaries and operator fixture hashes match.
Business fixtures and proof generators are bound to unchanged Git objects;
release-specific source changes are listed in `sourceChangeVerification`.

## Reproduce and limits

```sh
python3 -I work/release-0.20.0/verdict-comparison/verify_artifacts.py
python3 -I work/release-0.20.0/verdict-comparison/compare.py
python3 -I work/release-0.20.0/verdict-comparison/render.py
```

The initial comparison treated 16 random Alpine raw-result directory names as
added/removed files. The comparator now pairs generator roles, with exact-byte
JSON equality to `parallel.json` or `standalone.json#/parallelChecks` required
to distinguish the two parallel reports. Collision checks reject ambiguous
pairing. Original member names/hashes and the initial result remain retained.
Known `/workspace` proof roots are normalized alongside other CI roots.

The JSON retains every measured job/timing value and verifier/comparator/report
script hashes. Verification took 16.764s;
the final comparison took 7.111s.
These are analysis-command durations, not product performance measurements.
No browser defaults or verdict differences are removed. This checks retained
CI fixture executions without rerunning fixtures and cannot establish behavior
for every consuming project or a speed guarantee.
