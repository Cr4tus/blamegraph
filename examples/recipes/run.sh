#!/usr/bin/env bash
# Runs the build recipes from docs/ci-recipes.md against tiny programs. For each recipe it
# creates a git repository with two commits (the second computes a checksum twice), then runs
# `blamegraph gate --base-ref HEAD~1 --head-ref HEAD` and expects exit code 1 naming `checksum`.
#
# Usage: run.sh [recipe...]   recipes: rust rust-shared-target make cmake go (default: all)
# Needs Linux, perf and the toolchains. Without perf it only runs each build recipe once, so
# the recipes can be checked on a laptop. Set BLAMEGRAPH to the binary if it is not on PATH.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
examples=$(cd "$here/.." && pwd)
bg=${BLAMEGRAPH:-blamegraph}
recipes=("$@")
[ ${#recipes[@]} -gt 0 ] || recipes=(rust rust-shared-target make cmake go)
have_perf=1
command -v perf > /dev/null || have_perf=0

# --- sources: setup_<recipe> writes the build files; src_<recipe> <1|2> writes the program ---
setup_rust() {
  printf '[package]\nname = "app"\nversion = "0.1.0"\nedition = "2021"\n[profile.release]\ndebug = 1\n' > Cargo.toml
  printf 'target\n' > .gitignore
  mkdir -p src
}
src_rust() { cp "$examples/rust/versions/$([ "$1" = 1 ] && echo v1_baseline.rs || echo v2_regressed.rs)" src/main.rs; }
setup_rust-shared-target() { setup_rust; }
src_rust-shared-target() { src_rust "$@"; }

setup_make() {
  printf 'app: main.c\n\t$(CC) -O2 -g -fno-omit-frame-pointer -o app main.c\n' > Makefile
  printf 'app\n' > .gitignore
}
src_make() { cp "$examples/c/versions/$([ "$1" = 1 ] && echo v1_baseline.c || echo v2_regressed.c)" main.c; }

setup_cmake() {
  cat > CMakeLists.txt <<'CM'
cmake_minimum_required(VERSION 3.16)
project(app CXX)
set(CMAKE_BUILD_TYPE RelWithDebInfo)
set(CMAKE_CXX_FLAGS_RELWITHDEBINFO "-O2 -g -fno-omit-frame-pointer")
add_executable(app main.cpp)
CM
  printf 'build\n' > .gitignore
}
src_cmake() { cp "$here/cpp/v$1.cpp" main.cpp; }

setup_go() {
  printf 'module app\n\ngo 1.19\n' > go.mod
  printf 'app\n' > .gitignore
}
src_go() { cp "$here/go/v$1.go" main.go; }

# --- recipes: the exact flags a user would pass (plain functions: macOS ships bash 3.2) ---
recipe_build() {
  case $1 in
    rust) echo 'cargo build --release' ;;
    rust-shared-target) echo 'CARGO_TARGET_DIR="$BLAMEGRAPH_CACHE_DIR/cargo-target" cargo build --release && cp "$BLAMEGRAPH_CACHE_DIR/cargo-target/release/app" app' ;;
    make) echo 'make' ;;
    cmake) echo 'cmake -S . -B build -DCMAKE_BUILD_TYPE=RelWithDebInfo && cmake --build build --parallel' ;;
    go) echo 'go build -o app .' ;;
    *) return 1 ;;
  esac
}
recipe_bin() {
  case $1 in
    rust) echo 'target/release/app' ;;
    cmake) echo 'build/app' ;;
    *) echo 'app' ;;
  esac
}
recipe_extra() {
  case $1 in
    rust) echo '--env RUSTFLAGS=-Cforce-frame-pointers=yes' ;;
    rust-shared-target) echo '--env RUSTFLAGS=-Cforce-frame-pointers=yes --cache-dir .blamegraph-cache' ;;
    *) echo '' ;;
  esac
}

fail() { echo "recipes: $*" >&2; exit 1; }

check() {
  local name=$1 work build bin extra
  build=$(recipe_build "$name") || fail "unknown recipe $name"
  bin=$(recipe_bin "$name")
  extra=$(recipe_extra "$name")
  echo "== recipe: $name"
  work=$(mktemp -d)
  # shellcheck disable=SC2064
  trap "rm -rf '$work'" RETURN
  (
    cd "$work"
    git init -q -b main
    git config user.name recipes
    git config user.email recipes@example.invalid
    printf '[run]\nruns = 8\nwarmup = 1\n' > blamegraph.toml
    "setup_$name"
    local v
    for v in 1 2; do
      "src_$name" "$v"
      git add -A
      git commit -q -m "v$v"
    done
    if [ "$have_perf" = 0 ]; then
      echo "perf not found: running the build recipe only"
      mkdir -p .cache
      BLAMEGRAPH_CACHE_DIR="$PWD/.cache" bash -ec "$build" > build.log 2>&1 || { cat build.log >&2; fail "$name: build failed"; }
      [ -f "$bin" ] || fail "$name: $bin was not produced"
      return 0
    fi
    # shellcheck disable=SC2086
    set +e
    # CARGO_TARGET_DIR would move the executable out of target/, where the recipe expects it.
    env -u CARGO_TARGET_DIR "$bg" gate --base-ref HEAD~1 --head-ref HEAD --build "$build" --bin "$bin" \
      $extra --out out
    local code=$?
    set -e
    [ "$code" -eq 1 ] || fail "$name: expected exit code 1, got $code"
    grep -q checksum out/verdict.json || fail "$name: the verdict does not name checksum"
    [ "$(git worktree list | wc -l)" -eq 1 ] || fail "$name: a worktree was left behind"
  )
}

for r in "${recipes[@]}"; do
  check "$r"
done
echo "recipes finished: ${recipes[*]}"
