# Unreleased changes

Changes since [Seshat 0.20.2](0.20.2.md).

## Windows cleanup waits out a brief file lock

- On Windows, Seshat sometimes could not remove a job's temporary directory
  just after it stopped a browser. Windows reported a file as in use (error 32)
  although no browser process was left. The result then had a `cleanupError`
  and was incomplete.
- Seshat now retries that removal for up to two seconds, pausing 25 ms between
  attempts. In 474 repeated Windows Firefox runs the lock occurred 19 times and
  the retry removed the directory every time. Where the wait was timed, 8 of
  the 19, the first retry succeeded.
- "Directory not empty" (error 145) is retried in the same way. It was seen
  once in the same place and did not recur in those runs, so this part is
  untested against a real occurrence.
- A lock that lasts longer is reported as `cleanupError`, as before. No
  verdict or score changes.

What held the lock was not identified.

Resolves [#306](https://github.com/Binary-Balance/seshat/issues/306),
implemented in [#393](https://github.com/Binary-Balance/seshat/pull/393).
