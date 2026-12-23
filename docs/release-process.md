# Release process and repository settings

This page describes how a release is made and which repository settings the pipeline assumes.
The workflows live in `.github/workflows/`. `ci.yml`, `security.yml` and `dogfood.yml` have run on
GitHub; `release.yml` has not run yet, so expect to fix small things the first time.

## Workflows

| File | Runs on | Purpose |
|---|---|---|
| `ci.yml` | pull requests, `main`, merge queue | fmt, clippy, docs, tests, coverage, Linux end-to-end |
| `security.yml` | pull requests, `main`, weekly | cargo deny, cargo audit, dependency review |
| `dogfood.yml` | pull requests touching code | blamegraph gating its own `selfbench` example |
| `release.yml` | tags `vX.Y.Z` | verify, build, attest, GitHub release, optional crates.io publish |

Design choices:

* Jobs are ordered so that cheap checks (fmt) fail first, and independent jobs run in parallel.
  A concurrency group cancels the previous run of a pull request when a new commit arrives.
  Runs on `main` are never cancelled.
* Every workflow sets `permissions: contents: read` at the top. Jobs that need more (the
  release job, the dogfood comment) ask for it themselves.
* Actions are pinned to full commit SHAs with the version in a comment. Tags can be moved,
  SHAs cannot. Dependabot updates the pins weekly.
* Checkout uses `persist-credentials: false`, so later steps cannot reuse the token.
* The Linux end-to-end job runs `make e2e` in a privileged Podman container. It is
  `continue-on-error` because it relies on the runner kernel allowing `perf_event_open`. It is
  skipped for pull requests from forks, because it would run a privileged container built from
  code that nobody has reviewed, and its result should not block an outside contribution.
* The dogfood job runs on a shared runner, so it is advisory. Set the repository variable
  `DOGFOOD_BLOCKING` to `true` to make it fail the check after you have seen how noisy it is.
  The comment is posted only for pull requests from the same repository, because forks get a
  read-only token.
* Coverage uses `cargo-llvm-cov`, fails below 85 percent line coverage of the core crate, and
  writes a table to the job summary. The lcov file is a build artifact. No external service is
  needed.
* The release builds the CLI as a static musl binary for `x86_64` and `aarch64`, and the shim
  as a glibc shared library, because it is loaded into programs that use the system libc.

## Making a release

1. Move the `Unreleased` entries in `CHANGELOG.md` under a new `## [X.Y.Z] - date` heading,
   and set `version` in `[workspace.package]` and the `blamegraph-core` dependency version in
   `crates/blamegraph/Cargo.toml`. Also update the default `version` input in `action.yml`.
2. Merge that change to `main` through a pull request.
3. Tag the merge commit and push the tag: `git tag -s vX.Y.Z && git push origin vX.Y.Z`.
4. The `verify` job checks that the tag matches the workspace version, that the changelog has
   a section for it, and that the commit is on `main`. A tag containing a hyphen, such as
   `v0.2.0-rc.1`, is marked as a pre-release.
5. The workflow tests, builds both architectures, writes `SHA256SUMS`, creates a build
   provenance attestation and creates the GitHub release with the changelog section as notes.
6. Users can verify a download with `gh attestation verify <file> --repo Cr4tus/blamegraph`.

## Publishing to crates.io

The `publish-crates` job is disabled by default. It runs only when the repository variable
`PUBLISH_CRATES` is `true`, and then it waits for approval of the `crates-io` environment. It
publishes `blamegraph-core` and `blamegraph-alloc`, waits until the registry lists core, then
publishes `blamegraph`. `blamegraph-shim`, `testbed` and `calibrate` are `publish = false`; the
shim is shipped only in the release archive. Before the first release run
`cargo publish --dry-run -p blamegraph-core` and `-p blamegraph-alloc` locally. A dry run of
`blamegraph` itself only works after core is on the registry, because the CLI depends on it.

## Settings the owner has to configure

The pipeline does not change any setting. These are the values the pipeline assumes. The
second table says which of them are applied to `Cr4tus/blamegraph` and where they differ.

Branch protection (or a ruleset) for `main`:

* Require a pull request, with at least one approval and code owner review.
* Require the status checks `ci-ok`, `deny`, `audit` and `dependency-review` to pass, with
  branches up to date. Do not require `e2e` or the dogfood `gate` until you trust them.
* Require linear history, block force pushes and deletion, and apply the rules to admins.
* Enable the merge queue if you use it; `ci.yml` already listens to `merge_group`.

Actions settings:

* Set the default `GITHUB_TOKEN` permission to read-only.
* Require approval for workflow runs from first-time contributors, or from all outside
  collaborators.
* Allow only actions from GitHub and the verified creators you use, or only pinned SHAs.

Security settings:

* Enable the dependency graph, Dependabot alerts and security updates, secret scanning with
  push protection, and private vulnerability reporting (`SECURITY.md` points to it).

Tags and environments:

* Add a tag ruleset for `v*` so that only maintainers can create or move release tags.
* Create an environment named `crates-io` with yourself as required reviewer, restrict it to
  tags matching `v*`, and store the secret `CARGO_REGISTRY_TOKEN` there, not at repository
  level. Prefer a token scoped to publishing these three crates.
* Leave the variables `PUBLISH_CRATES` and `DOGFOOD_BLOCKING` unset until you want them.

### State of `Cr4tus/blamegraph` (2026-12-23)

| Setting | State |
|---|---|
| Branch protection on `main` | Applied, with two differences: no approval is required and admins are not bound, because the repository has one maintainer who could not approve their own pull requests. Required checks: `ci-ok`, `deny`, `audit`, `dependency-review`. Linear history, no force push, no deletion. |
| Merge queue | Not enabled. |
| `GITHUB_TOKEN` default | Read-only; workflows cannot approve pull requests. |
| Fork workflow approval | First-time contributors. |
| Allowed actions | Not restricted. All actions in the workflows are pinned to SHAs. |
| Dependabot alerts and security updates | Enabled. |
| Secret scanning and push protection | Enabled. |
| Private vulnerability reporting | Enabled. |
| Tag ruleset `release tags` | Active for `v*`: no deletion, no update, no non-fast-forward. Repository admins can bypass. |
| Environment `crates-io` | Created, owner is required reviewer, limited to `v*` tags. |
| Secret `CARGO_REGISTRY_TOKEN` in `crates-io` | Owner sets it (`gh secret set CARGO_REGISTRY_TOKEN --env crates-io`). |
| Variable `PUBLISH_CRATES` | Set to `true` just before the release tag is pushed. |
