# Unreleased changes

Changes since [Seshat 0.20.1](0.20.1.md).

## Test-file selection works on large suites

- Selection used to turn itself off for any Node or Jest suite of about 100
  tests, and report `missing-test-files`. The runner adapters dropped the tests
  each job ran once that evidence passed 16 KiB. They now record it in a file of
  its own, and Seshat reads up to 32 MiB of it per job. See
  [mutation execution](../configuration.md#mutation-execution).
- Selection also no longer fails when a test file loads a few hundred assessed
  sources.
- Above the limit, a setup's selection is `unavailable` with reason
  `test-evidence-too-large`. `invalid-test-evidence` covers an unreadable
  evidence file. Verdicts are unaffected in both cases.
- Reports show the tests each file ran as `testEvidence` on a setup's
  `baseline` and `coverage` rows, when mutation runs with selection enabled.
  The runner `report` no longer holds `testFiles`, `tests` or `fileCoverage`,
  so mutant rows no longer repeat them. See the
  [report format](../report-format.md#mutation-assessment).

Selection now takes effect on suites where it never did. A suite whose test
files depend on each other can set `"testSelection": false`.

Resolves [#388](https://github.com/Binary-Balance/seshat/issues/388),
implemented in [#389](https://github.com/Binary-Balance/seshat/pull/389).
