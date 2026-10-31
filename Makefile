export UID := $(shell id -u)
export GID := $(shell id -g)

PREFIX ?= /usr/local
CONFIG ?= $(or $(XDG_CONFIG_HOME),$(HOME)/.config)/locus

DEV := docker compose run --rm dev
GUI := docker compose run --rm gui
MUTANTS_MEM_PERCENT ?= 80

.DEFAULT_GOAL := help
.PHONY: help build test lint fmt ci release deps-check mutants shell gui-shell nested stage install docker-build clean-target clean

help: ## List targets
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-12s %s\n", $$1, $$2}'

build: ## Debug build of the workspace
	$(DEV) cargo build --workspace

test: ## Run the tests
	$(DEV) cargo xtask test

lint: ## fmt check and clippy
	$(DEV) cargo xtask lint

fmt: ## Format the code
	$(DEV) cargo fmt --all

ci: ## Every check: lint, tests, cargo deny, template
	$(DEV) cargo xtask ci

# Tags and drafts only a pushed master commit; with the tag already at
# HEAD, drafts its release again. git and gh run on the host for its
# credentials.
release: ## Check, tag, push and draft the GitHub release of a tagged version
	@command -v gh >/dev/null || { echo "make release needs gh, the GitHub CLI" >&2; exit 1; }
	git fetch --tags origin
	@tag=v$$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml); \
	if [ "$$(git rev-parse HEAD)" != "$$(git rev-parse origin/master)" ] && \
		[ "$$(git rev-parse -q --verify "refs/tags/$$tag^{commit}")" != "$$(git rev-parse HEAD)" ]; then \
		echo "HEAD is not origin/master; release a pushed master commit" >&2; exit 1; \
	fi
	$(DEV) cargo xtask dist
	@tag=$$(cat dist-bin/tag); version=$${tag#v}; name=locus-$$version-x86_64-linux; \
	if at=$$(git rev-parse -q --verify "refs/tags/$$tag^{commit}"); then \
		[ "$$at" = "$$(git rev-parse HEAD)" ] || { echo "$$tag already exists at another commit" >&2; exit 1; }; \
	else \
		git tag "$$tag" || exit 1; \
	fi; \
	git push origin "refs/tags/$$tag" && \
	gh release create "$$tag" --draft --verify-tag --title "Locus $$version" \
		--notes-file dist-bin/notes.md "dist-bin/$$name.tar.gz" "dist-bin/$$name.tar.gz.sha256"

deps-check: ## Report newer dependencies, tools and advisories
	$(DEV) cargo xtask deps-check

mutants: ## Mutation run, memory capped at MUTANTS_MEM_PERCENT (80)% of the host's: ARGS="..."
	@kib=$$(awk -v p=$(MUTANTS_MEM_PERCENT) '/^MemTotal:/ { printf "%d", $$2 * p / 100 }' /proc/meminfo); \
	echo "memory limit $$(awk -v k=$$kib 'BEGIN { printf "%.1f", k / 1048576 }') GiB ($(MUTANTS_MEM_PERCENT)% of the host's), no swap"; \
	MUTANTS_MEM=$${kib}k docker compose run --rm mutants cargo xtask mutants $(ARGS)

shell: ## Shell in the dev container
	$(DEV) bash

gui-shell: ## Shell in the container with the host Wayland socket
	$(GUI) bash

nested: ## Run Locus nested in the current session
	$(GUI) locus-session

# The checkout is also mounted at its host path so a config crate that
# depends on it by absolute path resolves inside the container.
stage: ## Release build into stage/; bin/locus is your config when CONFIG has one
	rm -rf stage
	$(DEV) cargo xtask install --prefix $(PREFIX) --destdir stage
	if [ -f $(CONFIG)/Cargo.toml ]; then \
		docker compose run --rm -v $(CURDIR):$(CURDIR) -v $(CONFIG):/config -w /config \
			-e CARGO_TARGET_DIR=/config/target dev \
			sh -c 'cargo test --release && cargo build --release' && \
		cp $(CONFIG)/target/release/my-locus stage$(PREFIX)/bin/locus; \
	fi

install: ## Copy stage/ into PREFIX (run with sudo, no build)
	test -d stage$(PREFIX) || { echo "run 'make stage' first" >&2; exit 1; }
	mkdir -p $(DESTDIR)$(PREFIX)
	cp -r --preserve=mode --remove-destination stage$(PREFIX)/. $(DESTDIR)$(PREFIX)/

docker-build: ## Rebuild the dev images
	docker compose build

clean-target: ## Empty the target volume and target/, keep downloads
	$(DEV) sh -c 'rm -rf "$$CARGO_TARGET_DIR"/* "$$CARGO_TARGET_DIR"/.[!.]*'
	rm -rf target

clean: ## Remove all build caches and staged files
	docker compose down --volumes
	rm -rf target stage dist-bin
