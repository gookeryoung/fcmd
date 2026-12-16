# fcmd 开发与分发入口。
#
# 所有逻辑在 scripts/make.sh（bash，Windows 走 Git Bash，Linux 直跑）；
# 本文件只做目标映射与参数透传，不在 Makefile 里写业务步骤。
#
# 常用：
#   make preflight      开工：工具链 + 脏工作区 + 快速门禁
#   make check-fast     秒级门禁（内环）
#   make check          提交前门禁（加单测）
#   make wheel-smoke    L3 门禁：wheel + uvx 冒烟

# Windows 上 PATH 里的 bash 可能是 Gow 的 win-bash（静默不执行脚本）或 WSL 存根，
# 都会让 make 目标无声失败。优先显式定位 Git for Windows 的 bash。
ifeq ($(OS),Windows_NT)
  GIT_BASH := $(firstword $(wildcard C:/PROGRA~1/Git/bin/bash.exe) $(wildcard C:/PROGRA~2/Git/bin/bash.exe) $(wildcard C:/Program\ Files/Git/bin/bash.exe) $(wildcard C:/Program\ Files\ \(x86\)/Git/bin/bash.exe))
endif

BASH_BIN ?= $(if $(GIT_BASH),$(GIT_BASH),bash)
V    ?=
DRY  ?=
FORCE ?=
BASELINE ?=
RUNS ?=
SCENARIOS ?=

ARGS = $(if $(V),--version "$(V)") $(if $(DRY),--dry-run) $(if $(FORCE),--force)
# 路径统一加引号：脚本路径不加引号会被 Windows 版 make 把 / 转成 \，
# bash 随后把 scripts/make.sh 当转义序列而找不到文件；bash 路径也可能含空格。
MKTASK = "$(BASH_BIN)" "scripts/make.sh"

.DEFAULT_GOAL := help
.PHONY: help version bump doctor audit preflight check check-fast fmt clippy test doc-lint constraint-check adr adr-check hooks gate-report feature-matrix bench bench-compare binary installer-smoke wheel sdist wheel-smoke build clean

help:
	@$(MKTASK) help

version:
	@$(MKTASK) version

bump:
	@$(MKTASK) bump $(ARGS)

doctor:
	@$(MKTASK) doctor

audit:
	@$(MKTASK) audit

preflight:
	@$(MKTASK) preflight

check:
	@$(MKTASK) check

check-fast:
	@$(MKTASK) check-fast

fmt:
	@$(MKTASK) fmt

clippy:
	@$(MKTASK) clippy

test:
	@$(MKTASK) test

doc-lint:
	@$(MKTASK) doc-lint

constraint-check:
	@$(MKTASK) constraint-check

adr:
	@$(MKTASK) adr

adr-check:
	@$(MKTASK) adr-check

hooks:
	@$(MKTASK) hooks

gate-report:
	@$(MKTASK) gate-report

feature-matrix:
	@$(MKTASK) feature-matrix

bench:
	@$(MKTASK) bench $(if $(RUNS),--runs "$(RUNS)") $(if $(SCENARIOS),--scenarios "$(SCENARIOS)")

bench-compare:
	@$(MKTASK) bench-compare $(if $(BASELINE),--baseline "$(BASELINE)") $(if $(RUNS),--runs "$(RUNS)") $(if $(SCENARIOS),--scenarios "$(SCENARIOS)")

binary:
	@$(MKTASK) binary

installer-smoke:
	@$(MKTASK) installer-smoke

wheel:
	@$(MKTASK) wheel

sdist:
	@$(MKTASK) sdist

wheel-smoke:
	@$(MKTASK) wheel-smoke

build:
	@$(MKTASK) build

clean:
	@$(MKTASK) clean