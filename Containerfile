# Linux environment with a real perf for the end-to-end tests.
# Build and run with `make e2e` (Podman). Not used for releases.
FROM docker.io/library/rust:1-bookworm

RUN apt-get update \
 && apt-get install -y --no-install-recommends linux-perf gcc golang-go \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY . .
ENV CARGO_TARGET_DIR=/src/target BLAMEGRAPH_E2E=1
RUN cargo build --release -p blamegraph -p testbed -p blamegraph-shim

# perf needs to be allowed to sample: run with --privileged, or with
# --cap-add=PERFMON --cap-add=SYS_ADMIN --security-opt seccomp=unconfined, on a host where
# kernel.perf_event_paranoid is 1 or lower.
CMD ["cargo", "test", "--release", "-p", "blamegraph", "--test", "real_perf", "--", "--test-threads=1", "--nocapture"]
