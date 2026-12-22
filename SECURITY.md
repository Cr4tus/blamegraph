# Security policy

## Supported versions

Only the latest released version receives security fixes.

## Reporting a vulnerability

Please do not open a public issue. Report privately through GitHub's "Report a vulnerability"
feature on the repository's Security tab, or by email to TODO(author). Include what you found,
how to reproduce it and the version. You should get a first answer within a week.

## Scope notes

* blamegraph runs the commands you give it and `perf`. It does not sandbox them. Do not run it
  on untrusted code in a job that has secrets.
* `blamegraph-shim` is injected into the profiled program with `LD_PRELOAD`.
* Parsers (`perf script` output, folded stacks, latency files, result directories) are meant
  to handle malformed input without panicking; a panic or hang on crafted input is a bug worth
  reporting.
