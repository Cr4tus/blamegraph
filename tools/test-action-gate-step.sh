#!/usr/bin/env bash
# Runs the "Run blamegraph" step of action.yml the way GitHub does (bash -e -o pipefail) against
# a fake blamegraph that exits with a chosen code, and checks that the step itself succeeds and
# records that code in its output. A confirmed regression exits 1, and the later steps (comment,
# fail on regression) depend on the step surviving it.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

ruby -ryaml -e '
  steps = YAML.load_file("action.yml")["runs"]["steps"]
  File.write(ARGV[0], steps.find { |s| s["id"] == "gate" }["run"])
' "$tmp/step.sh"

for code in 0 1 2 4; do
  printf '#!/bin/sh\nexit %s\n' "$code" > "$tmp/fake"
  chmod +x "$tmp/fake"
  : > "$tmp/output"
  env BIN="$tmp/fake" MODE=gate RUNS=3 METRICS=cpu OUT="$tmp/out" CONFIG=none \
    BASE_REF= HEAD_REF= BUILD_CMD= PROG_BIN= PROG_ARGS= WORKDIR= PROG_ENV= CACHE_DIR= \
    BUILD_TIMEOUT=60 BASE_CMD= HEAD_CMD= BASELINE= PR_BASE_SHA= PR_HEAD_SHA= \
    GITHUB_OUTPUT="$tmp/output" \
    bash --noprofile --norc -e -o pipefail "$tmp/step.sh"
  grep -qx "exit-code=$code" "$tmp/output" || {
    echo "FAIL: exit code $code was not recorded; output was:" >&2
    cat "$tmp/output" >&2
    exit 1
  }
done
echo "ok: the gate step records exit codes 0, 1, 2 and 4"
