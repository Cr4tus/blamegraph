#!/bin/sh
# Replays one upstream commit pair through blamegraph. It was run inside a container with this
# layout: /cs holds this script, the `templates/` folders (as `tpl-itoa`, `tpl-aho`) and a
# clone of each crate (`/cs/itoa`, `/cs/aho-corasick`); /target/release/blamegraph is built.
# Each variant is checked out as a git worktree, the driver is built against it, and the gate
# compares the two driver binaries. Only a template and the commit hashes change per case.
# usage: run-case.sh NAME REPO TEMPLATE BASE_SHA HEAD_SHA ARG [extra gate args]
set -eu
name=$1; repo=$2; tpl=$3; bsha=$4; hsha=$5; arg=$6; shift 6
export CARGO_BUILD_JOBS=2 RUSTFLAGS="-C force-frame-pointers=yes"
for v in base head; do
  sha=$bsha; [ $v = head ] && sha=$hsha
  src=/cs/wt-$name-$v
  [ -d "$src" ] || git -C /cs/$repo worktree add -q --detach "$src" "$sha"
  d=/cs/drv-$name-$v; rm -rf "$d"; mkdir -p "$d"; cp -r /cs/$tpl/* "$d"/
  sed -i "s#@SRC@#$src#" "$d/Cargo.toml"
  CARGO_TARGET_DIR=/cs/tgt-$name-$v cargo build --release -q --manifest-path "$d/Cargo.toml" 2>&1 | grep -E '^error' -A5 | head -12 || true
done
cd /cs/$repo
mkdir -p /cs/out-$name
/target/release/blamegraph gate --base "/cs/tgt-$name-base/release/drv $arg" --head "/cs/tgt-$name-head/release/drv $arg" \
  --runs 12 --metrics cpu --git-base "$bsha" --git-head "$hsha" --out /cs/out-$name "$@" 2>&1 | tail -25
echo "exit-code=$?"
