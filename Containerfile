# Linux environment with a real perf for the end-to-end tests and the MSRV check.
# Build and run with `make e2e` (Podman). Not used for releases.
# The base image is pinned by digest; bump it on purpose.
FROM docker.io/library/rust:1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d

RUN apt-get update \
  && apt-get install -y --no-install-recommends linux-perf gcc g++ make cmake golang-go git valgrind musl-tools \
      libjemalloc-dev libmimalloc-dev libgoogle-perftools-dev \
 && rm -rf /var/lib/apt/lists/* \
 && rustup toolchain install stable --profile minimal --component rustfmt --component clippy \
 && rustup default stable \
 && rustup target add "$(uname -m)-unknown-linux-musl" \
 && rustup toolchain uninstall "$(rustc --version | cut -d' ' -f2)-$(rustc -vV | sed -n 's/^host: //p')" \
 && rustup toolchain install 1.88.0 --profile minimal --component clippy \
 && useradd --create-home --uid 1000 bg \
 && mkdir -p /home/bg/.cargo /target && chown bg:bg /home/bg/.cargo /target

USER bg
WORKDIR /src
# The source is mounted at /src by `make e2e`; the build output and the cargo registry live
# in named volumes so reruns are incremental.
ENV CARGO_HOME=/home/bg/.cargo CARGO_TARGET_DIR=/target BLAMEGRAPH_E2E=1 \
    BLAMEGRAPH=/target/release/blamegraph

# perf needs permission to sample: run with seccomp unconfined (the default profile blocks
# perf_event_open) and, on a host with kernel.perf_event_paranoid above 1, expect user-space
# sampling only (blamegraph falls back to it and says so).
CMD ["sh", "-ec", "\
cargo build --release --locked -p blamegraph -p testbed -p blamegraph-shim; \
cargo test --release --locked -p blamegraph --test real_perf --test ref_flow -- --test-threads=1; \
cargo test --release --locked -p blamegraph --test precise_stacks -- --test-threads=1; \
cargo test --release --locked -p blamegraph-shim -p blamegraph-alloc --tests -- --test-threads=1; \
for d in c rust; do bash examples/$d/demo.sh; done; \
bash examples/recipes/run.sh"]
