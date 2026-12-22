#!/usr/bin/env bash
# Reproduces a regression and its fix with blamegraph on a single-file Rust program.
#
# 1. Commit v1, then commit v2, which computes the checksum twice.
#    `blamegraph gate` fails (exit code 1) and names `checksum`.
# 2. Commit v3, which removes the extra call. The gate against v1 passes (exit code 0).
#
# Needs Linux, perf, rustc and git. Set BLAMEGRAPH to the binary if it is not on PATH.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
bg=${BLAMEGRAPH:-blamegraph}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

git init -q -b main
git config user.name demo
git config user.email demo@example.invalid
cp "$here/blamegraph.toml" .
mkdir -p src bin

commit_and_build() { # <version file> <binary name>
  cp "$here/versions/$1" src/main.rs
  git add src/main.rs blamegraph.toml
  git commit -q -m "$2"
  rustc -O -g -C force-frame-pointers=yes -o "bin/$2" src/main.rs
}

expect_exit() { # <expected> <command...>
  local want=$1; shift
  set +e
  "$@"
  local got=$?
  set -e
  if [ "$got" -ne "$want" ]; then
    echo "demo: expected exit code $want, got $got" >&2
    exit 1
  fi
}

commit_and_build v1_baseline.rs baseline
commit_and_build v2_regressed.rs regressed
echo "== gate: baseline vs regressed (expect a regression in checksum)"
expect_exit 1 "$bg" gate --base bin/baseline --head bin/regressed \
  --git-base HEAD~1 --git-head HEAD --out out-regressed

commit_and_build v3_fixed.rs fixed
echo "== gate: baseline vs fixed (expect a pass)"
expect_exit 0 "$bg" gate --base bin/baseline --head bin/fixed --out out-fixed
echo "demo finished: the gate failed on the regression and passed on the fix"
