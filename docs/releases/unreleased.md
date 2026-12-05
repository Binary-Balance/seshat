# Unreleased changes

Changes since [Seshat 0.20.0](0.20.0.md).

- A block comment such as `/*/ x */` between an operand and its operator no
  longer makes the whole file an input error.
- With `typecheckMutants` and two or more workers, a worker's typecheck no
  longer raises the [mutant time limit](../configuration.md#mutant-time-limits).
  Only test baselines set it.
- An incomplete source now says why. A function left `unknown` because the
  reports hold no statement coverage for it adds an entry to `problems`, and
  the terminal report prints each source's coverage problems.
- Unix `SIGHUP`, which a closed terminal sends, cancels a run as `SIGTERM`
  does: owned jobs stop, the report has `cancelled: true` and `signal: 1`, and
  the exit status is `129`. A `SIGHUP` that was already ignored when the native
  executable started, as under `nohup`, stays ignored.
- A job that reaches its deadline and also has a process, pipe or cleanup error
  is `timed-out` in every case. With a valid receipt it was `execution-error`.
  It still cannot continue the run or count as a kill.
- After an input error the compiler findings helper no longer runs. Its finding
  is `unknown` and no job is attempted.
- A test-selection fallback caused by an unusable test-file path reports the
  code `file-outside-capture`, `unverified-file-identity` or
  `invalid-file-identity`, never free text.
- A malformed browser entry or compiler findings receipt yields `unknown`
  instead of a panic, and `mutation.error` keeps the first run error.
- A compiler findings receipt with an unknown field, without `state` or
  `unsupported`, or with a wrongly typed strictness or inferred-any summary
  field is rejected as a whole:
  compiler strictness and inferred any are `unknown` with an
  `invalid compiler strictness receipt` error. Such a receipt was copied
  into the report before. The bundled helper always writes a valid receipt.
- The compiler findings helper now follows the cleanup rule of every other
  job. If its process exit cannot be confirmed, its output pipe stays open or
  its temporary files cannot be removed, no further job starts and the
  assessment is incomplete. Other helper failures still only leave the finding
  `unknown`. The helper's job record now stays in the report on every path.
- Test-file selection recognises a runner program whose name differs only in
  case, such as `Node.EXE`, as run diagnostics and compiler findings already
  did. Such commands used to keep the full test command for every mutant.
- In run diagnostics, a declared or locked runner or Node version that is not
  a canonical `major.minor.patch`, such as `029.7.0`, is now `not-comparable`
  instead of `mismatch`, as a version range already was.
- With `--experimental-switching`, each prepared source holds only its own
  mutants' alternatives. It used to repeat a placeholder for every mutant in
  earlier sources, so prepared sources grew quadratically with the number of
  source files.
- On Linux, a project under a directory that the user can enter but not
  list (execute permission without read) no longer fails with "Permission
  denied". macOS still needs read permission on every ancestor directory.
