.DEFAULT_GOAL := release

CARGO ?= cargo
CARGO_TARGET_DIR ?= target
STRIP ?= strip
ASSET := mp4-streaming-linux-amd64.bin
PORTABLE_TARGET := x86_64-unknown-linux-musl
PORTABLE_BUNDLE_DIR := $(abspath $(CARGO_TARGET_DIR)/portable-bundle)
PORTABLE_SOURCES := mp4-streaming-media-sources.tar

.PHONY: build release portable-release test

build:
	$(CARGO) build --locked --release

release: build
	install -Dm755 "$(CARGO_TARGET_DIR)/release/mp4-streaming" "dist/$(ASSET)"

portable-release:
	bash ci/build-portable-media.sh "$(PORTABLE_BUNDLE_DIR)"
	MP4_STREAMING_BUNDLE_DIR="$(PORTABLE_BUNDLE_DIR)" CARGO_TARGET_DIR="$(CARGO_TARGET_DIR)" \
		$(CARGO) test --locked --release --target $(PORTABLE_TARGET) --features portable --all-targets
	MP4_STREAMING_BUNDLE_DIR="$(PORTABLE_BUNDLE_DIR)" CARGO_TARGET_DIR="$(CARGO_TARGET_DIR)" \
		$(CARGO) build --locked --release --target $(PORTABLE_TARGET) --features portable
	install -d dist
	$(STRIP) -o "dist/.$(ASSET).tmp" "$(CARGO_TARGET_DIR)/$(PORTABLE_TARGET)/release/mp4-streaming"
	readelf -lW "dist/.$(ASSET).tmp" > "$(PORTABLE_BUNDLE_DIR)/program-headers"
	readelf -dW "dist/.$(ASSET).tmp" > "$(PORTABLE_BUNDLE_DIR)/dynamic-section"
	awk '$$1 == "INTERP" { exit 1 }' "$(PORTABLE_BUNDLE_DIR)/program-headers"
	awk '$$2 == "(NEEDED)" { exit 1 }' "$(PORTABLE_BUNDLE_DIR)/dynamic-section"
	install -m644 "$(PORTABLE_BUNDLE_DIR)/$(PORTABLE_SOURCES)" "dist/$(PORTABLE_SOURCES)"
	mv -f "dist/.$(ASSET).tmp" "dist/$(ASSET)"

test:
	$(CARGO) test --locked --all-targets
