# Development tasks. The end-to-end suite needs Podman and a Linux kernel that lets perf sample.
IMAGE := blamegraph-e2e
CONTAINER := blamegraph-e2e-run

.PHONY: check test image e2e linux-check e2e-clean bench

check:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	cargo test --workspace --all-features
	cargo doc --workspace --no-deps

test:
	cargo test --workspace --all-features

# The source is mounted read-only; build output and the cargo registry use named volumes.
# CARGO_BUILD_JOBS is passed through when set: the default Podman machine has 2 GB of memory,
# and a build with one compiler per CPU can be killed (exit code 137). Try CARGO_BUILD_JOBS=2.
RUN := podman run --rm --name $(CONTAINER) --security-opt seccomp=unconfined \
	--security-opt label=disable --userns=keep-id:uid=1000,gid=1000 -e CARGO_BUILD_JOBS \
	-v "$(CURDIR)":/src:ro -v $(IMAGE)-target:/target -v $(IMAGE)-cargo:/home/bg/.cargo

image:
	podman build -t $(IMAGE) -f Containerfile .

e2e: image
	$(RUN) $(IMAGE)

# Runs fmt, clippy and the tests on Linux, then checks the declared minimum Rust version.
linux-check: image
	$(RUN) $(IMAGE) sh -ec 'cargo fmt --all -- --check; \
	  cargo clippy --locked --workspace --all-targets --all-features -- -D warnings; \
	  cargo test --locked --workspace --all-features; \
	  cargo +1.88.0 check --locked --workspace --all-targets'

e2e-clean:
	-podman rm -f $(CONTAINER)
	-podman rmi $(IMAGE)
	-podman volume rm $(IMAGE)-target $(IMAGE)-cargo

bench:
	cargo bench -p blamegraph-core
