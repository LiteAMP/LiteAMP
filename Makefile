.DEFAULT_GOAL := help
.SILENT:

# Reject the entire invocation before Make can run the first of several goals.
ifneq ($(filter-out default undefined,$(origin MAKECMDGOALS)),)
$(error Do not override MAKECMDGOALS)
endif
override goals := $(or $(value MAKECMDGOALS),help)
ifneq ($(goals),$(strip $(goals)))
$(error Invalid target spacing. Run make help)
endif

ifeq ($(words $(goals)),1)
ifeq ($(filter help dev build check release release:patch release:minor release:major release:beta release:rc,$(goals)),)
$(error Unknown target. Run make help)
endif
override LITEAMP_MAKE_VERSION := $(patsubst release:%,%,$(patsubst release,patch,$(goals)))
else
ifneq ($(firstword $(goals)):$(words $(goals)),release:2)
$(error Use one target or make release VERSION)
endif

# Only a literal version may become a second, inert target. Reconstructing it
# rejects extra separators and missing parts before any recipe is scheduled.
override LITEAMP_MAKE_VERSION := $(word 2,$(goals))
override channel := $(if $(findstring -rc.,$(LITEAMP_MAKE_VERSION)),rc,beta)
override parts := $(subst ., ,$(subst -$(channel)., ,$(LITEAMP_MAKE_VERSION)))
override counter := $(word 4,$(parts))
override normalized := $(word 1,$(parts)).$(word 2,$(parts)).$(word 3,$(parts))$(if $(counter),-$(channel).$(counter))
override remove_digits = $(if $(2),$(call remove_digits,$(subst $(firstword $(2)),,$(1)),$(wordlist 2,10,$(2))),$(strip $(1)))
override invalid := $(call remove_digits,$(parts),0 1 2 3 4 5 6 7 8 9)$(filter-out 3 4,$(words $(parts)))
override invalid += $(filter 0%,$(filter-out 0,$(parts)))$(filter 0,$(or $(counter),$(firstword $(parts))))
ifneq ($(if $(strip $(invalid)),,$(normalized)),$(LITEAMP_MAKE_VERSION))
$(error Expected make release X.Y.Z-beta.N, X.Y.Z-rc.N or X.Y.Z)
endif
.PHONY: $(LITEAMP_MAKE_VERSION)
$(LITEAMP_MAKE_VERSION): ;
endif

# Pass literal values to Node without constructing a shell command from them.
export LITEAMP_MAKE_VERSION
ifneq ($(origin PUSH),undefined)
override PUSH := $(value PUSH)
export PUSH
endif
ifneq ($(origin STABLE),undefined)
override STABLE := $(value STABLE)
export STABLE
endif
ifneq ($(origin DRY_RUN),undefined)
override DRY_RUN := $(value DRY_RUN)
export DRY_RUN
endif

# Match scripts/env.ps1 when the optional Windows toolchain is present.
ifeq ($(OS),Windows_NT)
ifneq ($(wildcard .tools/cargo/bin/cargo.exe),)
export CARGO_HOME := $(subst /,\,$(CURDIR)/.tools/cargo)
export RUSTUP_HOME := $(subst /,\,$(CURDIR)/.tools/rustup)
ifeq ($(findstring ;$(CARGO_HOME)\bin;,;$(PATH);),)
export PATH := $(CARGO_HOME)\bin;$(PATH)
endif
endif
endif

.PHONY: help check build dev release release\:patch release\:minor release\:major release\:beta release\:rc
help:
	@echo LiteAMP commands
	@echo make dev                      Start the desktop development app
	@echo make check                    Check release versions and tests
	@echo make build                    Build local release packages
	@echo make release                  Advance the prerelease number or stable patch and build locally
	@echo make release:patch            Same as make release
	@echo make release:minor            Advance the minor version
	@echo make release:major            Advance the major version
	@echo make release:beta             Advance the beta version
	@echo make release:rc               Start or advance a release candidate
	@echo make release 1.0.0-rc.1       Use an explicit version
	@echo DRY_RUN=1 previews, STABLE=1 confirms stable, PUSH=1 creates a GitHub draft

check:
	npm run release:check

build:
	npm run release:build

dev:
	npm run desktop

release release\:patch release\:minor release\:major release\:beta release\:rc:
	node scripts/make-release.mjs
