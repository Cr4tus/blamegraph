# Build recipes

Each recipe below is the complete set of flags for `blamegraph gate` (or the inputs of the
GitHub Action) for one toolchain. They are not just examples: `examples/recipes/run.sh` creates
a repository with two commits of a small program per toolchain, runs exactly these recipes with
`--base-ref HEAD~1 --head-ref HEAD` and requires exit code 1 with `checksum` named as the
culprit. `make e2e` runs it in a Linux container with perf. Without perf the script runs each
build recipe once, which is how the recipes were checked on a laptop.

Common to all of them: build with symbols and frame pointers (see
[CI setup](ci-setup.md)), and run from a full checkout (`fetch-depth: 0` on GitHub).

## Rust (cargo)

```sh
blamegraph gate --base-ref origin/main --head-ref HEAD \
  --build "cargo build --release" --bin target/release/myapp \
  --env RUSTFLAGS=-Cforce-frame-pointers=yes -- --bench
```

Set `debug = 1` under `[profile.release]` in `Cargo.toml` so that symbols stay. Each worktree
has its own `target` directory, so the first build of each side is a full build. To share
compiled dependencies between the two sides and between runs, put the target directory in the
cache directory and copy the executable out:

```sh
blamegraph gate --base-ref origin/main --cache-dir .blamegraph-cache \
  --build 'CARGO_TARGET_DIR="$BLAMEGRAPH_CACHE_DIR/cargo-target" cargo build --release && cp "$BLAMEGRAPH_CACHE_DIR/cargo-target/release/myapp" myapp' \
  --bin myapp --env RUSTFLAGS=-Cforce-frame-pointers=yes
```

If `CARGO_TARGET_DIR` is set in your environment, the executable is not under `target/`: unset
it for the gate, or add `--target-dir target` to the build command.

In a workspace, give the package: `cargo build --release -p myapp`.

## C and C++ (make)

```sh
blamegraph gate --base-ref origin/main --build make --bin app
```

with a Makefile that builds with `-O2 -g -fno-omit-frame-pointer`. Pass flags from outside if
your Makefile allows it: `--build 'make CFLAGS="-O2 -g -fno-omit-frame-pointer"'`.

## C and C++ (cmake)

```sh
blamegraph gate --base-ref origin/main \
  --build 'cmake -S . -B build -DCMAKE_BUILD_TYPE=RelWithDebInfo && cmake --build build --parallel' \
  --bin build/app
```

`RelWithDebInfo` gives `-O2 -g`; add `-fno-omit-frame-pointer` through
`-DCMAKE_CXX_FLAGS_RELWITHDEBINFO="-O2 -g -fno-omit-frame-pointer"` or in `CMakeLists.txt`.
Build directories are per worktree, so nothing leaks between base and head.

## Go

```sh
blamegraph gate --base-ref origin/main --build "go build -o app ." --bin app
```

Go keeps frame pointers on amd64 and arm64, so the default call-graph mode works. The module
cache is shared by the worktrees, so dependencies are downloaded once.

## GitHub Action

```yaml
- uses: actions/checkout@v4
  with:
    fetch-depth: 0
- uses: Cr4tus/blamegraph@v0.1.0
  with:
    build-cmd: cargo build --release
    bin: target/release/myapp
    args: --bench
    env: |
      RUSTFLAGS=-C force-frame-pointers=yes
```

`base-ref` defaults to the pull request's base commit and `head-ref` to the checked-out commit.
