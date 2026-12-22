# Development tasks. The end-to-end suite needs Podman and a Linux kernel that lets perf sample.
IMAGE := blamegraph-e2e
CONTAINER := blamegraph-e2e-run

.PHONY: check test e2e e2e-clean bench

check:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets --all-features -- -D warnings
	cargo test --workspace --all-features
	cargo doc --workspace --no-deps

test:
	cargo test --workspace --all-features

e2e:
	podman build -t $(IMAGE) -f Containerfile .
	podman run --rm --name $(CONTAINER) --privileged $(IMAGE)

e2e-clean:
	-podman rm -f $(CONTAINER)
	-podman rmi $(IMAGE)

bench:
	cargo bench -p blamegraph-core
