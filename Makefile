export UID := $(shell id -u)
export GID := $(shell id -g)

DEV := docker compose run --rm dev
GUI := docker compose run --rm gui

.PHONY: build test lint fmt deny ci snap shell gui-shell nested docker-build docker-clean install

build:
	$(DEV) cargo build --workspace

test:
	$(DEV) cargo xtask test

lint:
	$(DEV) cargo xtask lint

fmt:
	$(DEV) cargo fmt --all

deny:
	$(DEV) cargo xtask deny

ci:
	$(DEV) cargo xtask ci

snap:
	$(DEV) cargo xtask snap

shell:
	$(DEV) bash

gui-shell:
	$(GUI) bash

nested:
	$(GUI) locus-session

# Outside docker: installs into the host's PREFIX (default /usr/local).
install:
	cargo xtask install $(if $(PREFIX),--prefix $(PREFIX)) $(if $(DESTDIR),--destdir $(DESTDIR))

docker-build:
	docker compose build

docker-clean:
	docker compose down --volumes
