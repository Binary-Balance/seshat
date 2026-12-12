# Unreleased changes

Changes since [Seshat 0.20.2](0.20.2.md).

## Windows cleanup waits out a brief file lock

- On Windows, Seshat sometimes could not remove a job's temporary directory
  just after it stopped a browser. Windows reported a file as in use (error
  32). Where a process list was taken, no browser process was left. The result
  then had a `cleanupError` and was incomplete.
- Seshat now retries that removal for up to two seconds, pausing 25 ms between
  attempts. In 474 repeated Windows Firefox runs the lock occurred 19 times and
  the retry removed the directory every time. Where the wait was timed, 8 of
  the 19, the first retry succeeded.
- "Directory not empty" (error 145) is retried in the same way, because
  Windows removes a deleted file only once its last handle closes. It was seen
  once, on the run's own scratch copy and not on a job's temporary directory,
  and did not recur in those runs. Its cause is not known, and this part is
  untested against a real occurrence.
- A lock that lasts longer is reported as `cleanupError`, as before. No
  verdict or score changes.

What held the lock was not identified.

Resolves [#306](https://github.com/Binary-Balance/seshat/issues/306),
implemented in [#393](https://github.com/Binary-Balance/seshat/pull/393).

## Vitest browser jobs no longer depend on port 63315

- On some Windows machines every Vitest browser baseline failed at startup
  with `listen EACCES: permission denied ::1:63315`. 63315 is Vitest's fixed
  default port for its browser server. Windows reserves port ranges that
  differ between machines and refuses a port inside one, and Vite moves to
  another port only when one is in use.
- Seshat's browser plugin now gives each job a free port that the operating
  system picks. A port set with `test.api.port` or `--api.port` is kept. See
  [Vitest browser mode](../configuration.md#vitest-browser-mode).
- If the system still refuses the port, the baseline's output now names the
  port and says to set `test.api.port`. On Windows it also gives the command
  that lists the reserved ranges.

A one-off Windows run reserved 63315 through the Windows port reservation API
and confirmed three points: listening on it failed with `EACCES`, browser
jobs still passed, and a project that set that port got the new message. The
original failure's cause was inferred from its error and not recorded. The
regular checks confirm that jobs no longer share one fixed port, and they
simulate the refusal.

Resolves [#366](https://github.com/Binary-Balance/seshat/issues/366),
implemented in [#395](https://github.com/Binary-Balance/seshat/pull/395).
