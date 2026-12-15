.DEFAULT_GOAL := release

CARGO ?= cargo
CARGO_TARGET_DIR ?= target
ASSET := mp4-streaming-linux-amd64.bin

.PHONY: build release test

build:
	$(CARGO) build --locked --release

release: build
	install -Dm755 "$(CARGO_TARGET_DIR)/release/mp4-streaming" "dist/$(ASSET)"

test:
	$(CARGO) test --locked --all-targets
