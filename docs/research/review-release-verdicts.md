# 0.20.0 → 0.20.1 native verdict comparison

All **5,791 paired outcome records** retain their verdict and
counted-kill flag: 5,120 mutation and
671 extreme/pseudo-testing records.
All **865 full source arrays** (920 records),
scores and completion states match. 0 verdicts changed;
0 reports were added and 0 removed.
481 full reports are complete and 384 remain incomplete.

Compared 1,404 report pairs from 10 artifact pairs.
All consumed JSON matched official GitHub artifact ZIP digests and member bytes:
20 ZIPs and 300 JSON members.
The 0.20.0 side is the same 10 artifacts, with the same member
hashes, that the [previous comparison](history-release-verdicts.md) verified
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

Baseline direct build head: `b9066e16b125b3c196344427f1364c3acb893256`
([PR #318](https://github.com/Binary-Balance/seshat/pull/318)).
Candidate direct build head: `ed72431637f595e86298b269fef400ad5d593a7c`
([PR #386](https://github.com/Binary-Balance/seshat/pull/386)), which updates
`serde_json` on the 0.20.1 source prepared in
[PR #385](https://github.com/Binary-Balance/seshat/pull/385).
Exact source revisions, Git object IDs, artifact IDs/digests and member hashes
are in [comparison JSON](review-release-verdicts.json) and
[artifact verification](review-release-artifacts.json).

## Observed differences

None is a verdict, score, completion-state or source-assessment difference,
and none maps to a behaviour change in the [release notes](../releases/0.20.1.md).

- **Changed example file.** In the workspaces public example, test selection
  changes from `unavailable` (`attribution-unavailable`) to `available` in
  5 reports, one in each non-Alpine package proof. Their
  25 mutant records now run the selected test file, not the full command.
  Verdicts, scores and job counts match. Cause:
  [#365](https://github.com/Binary-Balance/seshat/pull/365) made
  `examples/workspaces/collect-node.mjs` set `SESHAT_NODE_ISTANBUL`, as the
  Node example's collector does. The Node example reports `available` in both
  releases. The example changed, not Seshat. The release notes record it
  under internal changes.
- **Injected faults, which vary by design.** 18 setup states change
  between `not-run` and `execution-error` in injected source-corruption cases,
  where the corruption races with other workers; 16 report occurrences
  change total jobs by one. Overall verdicts and incomplete states match.
- **Receipt numbering and Windows exits.** 22 execution-state differences
  are missing-receipt filename numbering, 20 of them in injected
  receipt-error cases. 7 cancelled Windows child exits differ between
  `-1073741510` and `1`, in both directions; cancellation flags match.
- **Node patch release.** The macOS ARM64 latest-Node job asks for the latest
  Node 24.x in both builds and ran 24.23.0 instead of 24.22.3.
  622 recorded Node version fields differ, all in that job.
- **Diagnostic text.** Timing-ranked diagnostics, runner diagnostic text and
  temporary paths differ. Their exact portable values remain visible. No
  diagnostic-string equivalence is inferred from matching verdicts.
  5 Jest configuration errors quote adapter source lines that
  [#357](https://github.com/Binary-Balance/seshat/pull/357) and the formatting
  in [#362](https://github.com/Binary-Balance/seshat/pull/362) rewrote.
- **Build identity.** 45 expected missing-package errors reflect
  0.20.0 → 0.20.1; 4 supervision binary hashes and
  1 host kernel value differ. All 340 process-summary
  differences are stderr text that differs only in digits. No shared numeric
  process status changes.

All 849 shared CLI statuses and 981 shared
numeric process statuses match. Worker/prepared-baseline job counts match;
total-job arithmetic passes for all 865 full reports.
Selection-proof and cancellation summaries and operator fixture hashes match.

## Source binding

Between the two builds the review restructured the proof scripts and
workflows. Artifact names, JSON member names, report pointers and scenario
lists are still the same. As before, the latest Node version directory and
the random suffixes of Alpine raw-result directories are paired by role.

Fixtures are unchanged Git objects except `examples/workspaces/collect-node.mjs`.
The 16 proof generators are not: every one changed. The comparison
therefore no longer binds generators to unchanged objects. It checks that each
of the 127 changed proof, example and workflow paths traces only to
the 19 listed commits, recorded per path in `fixtureSourceVerification`. Scenario
identity rests on unchanged report pointers, outcome identities, source arrays
and fixture hashes.

The candidate build head also updates `serde_json` from 1.0.151 to 1.0.157 in
`crates/seshat`. That commit changes no proof, example or workflow path.

## Reproduce and limits

The scripts are in the main checkout's ignored work directory, under
`work/release-0.20.1/verdict-comparison/`. Run them from the release checkout.
`run.py` keeps each log and the run record that the renderer reads.

```sh
scripts=<main checkout>/work/release-0.20.1/verdict-comparison
python3 -I "$scripts/run.py" verify_artifacts.py verification.log verification-run.json
python3 -I "$scripts/run.py" compare.py comparison.log comparison-run.json
python3 -I "$scripts/render.py"
```

The scripts are the 0.20.0 ones with these changes. No assertion was dropped.

- Relaxed: fixtures must be identical Git objects, except the workspaces
  collector (#365).
- Replaced: the assertions that generators are unchanged, and that exactly
  three proof paths changed, by the commit tracing above.
- Relaxed: three catch-all guards in the renderer, for execution states,
  assessment fields and supplemental fields. They now also accept the
  workspaces selection fields with their exact expected values (#365), and
  Node version fields that change from 24.22.3 to 24.23.0 in the macOS
  ARM64 latest-Node job. No commit explains the Node change: the workflow
  setting is the same and the runner supplied a newer patch release.
- Added: the 0.20.0 side must match the previous comparison's candidate side.
  Stderr differences must be digits only.
- Updated for the rebuilt candidate: the expected candidate build head, and
  the listed commit for the 0.20.1 preparation, which is now its squash
  merge on `main` (#385).

The JSON retains every measured job/timing value and verifier/comparator/report
script hashes. Verification took 10.477s;
the final comparison took 16.904s.
These are analysis-command durations, not product performance measurements.
No browser defaults or verdict differences are removed. This checks retained
CI fixture executions without rerunning fixtures and cannot establish behavior
for every consuming project or a speed guarantee. Matching verdicts show no
regression on these fixtures. They are not evidence for the fixes in the
release notes, none of which changes a compared field here.
