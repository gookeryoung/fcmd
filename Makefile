# Makefile - fcmd project shortcuts
# Run `make help` to list all available commands

PYTEST_JOBS := 8  # pytest-xdist worker count; 8 by default on Windows to avoid handle exhaustion
# 定向验证基准：HEAD = 未提交改动；阶段收尾 / PR 用 BASE=origin/main
BASE ?= HEAD
# make retest 透传给 pytest 的额外参数，如 PYTEST_EXTRA="--tb=long -x"
PYTEST_EXTRA ?=

# Override with: make push REMOTES="origin codeup"
REMOTES = $(shell git remote)

.PHONY: help sync build b clean c test test-all cov lint typecheck typecheck-ci check check-docs check-fast flow gitkeep-check adr-check adr-find constraint-check preflight go verify-changed verify-changed-plan retest prek bump patch minor major push bench-filescan bench-startup

help: ## Show this help
	@uv run python -c "import re,sys;ms=[(m.group(1),m.group(2).strip()) for f in sys.argv[1:] for l in open(f,encoding='utf-8') if (m:=re.match(r'^([a-zA-Z][\w -]*):.*?##\s*(.*)',l))];[print(f'  {n:<14} {d}') for n,d in ms]" $(MAKEFILE_LIST)

sync: ## Install development dependencies
	uv sync --extra dev

build b: ## Build distribution packages (wheel + sdist)
	uv build

clean c: ## Remove build artifacts and caches
	rm -rf build/ dist/ wheels/ *.egg-info htmlcov/ .coverage .coverage.* coverage.xml .pytest_cache/
	rm -rf .ruff_cache/ .pyrefly_cache/ .mypy_cache/
	find src tests scripts -type d -name __pycache__ -exec rm -rf {} +
	find src tests scripts -type f -name "*.py[oc]" -delete

test: ## Run fast tests (skips @pytest.mark.slow)
	uv run pytest -m "not slow" -n $(PYTEST_JOBS)

test-all: ## Run all tests including @pytest.mark.slow
	uv run pytest -n $(PYTEST_JOBS)

cov: ## Run tests and generate an HTML coverage report (threshold from .coveragerc)
	uv run pytest --cov --cov-report=term --cov-report=html -n $(PYTEST_JOBS)
	@uv run python -c "print('Coverage report: htmlcov/index.html')"

lint: ## Lint code style (ruff)
	uv run ruff check .
	uv run ruff format --check .

typecheck: ## Type check (pyrefly)
	uv run pyrefly check

typecheck-ci: ## Type check (pyrefly, CI platform linux - catch cross-platform issues)
	uv run pyrefly check --python-platform linux

gitkeep-check: ## 校验占位目录未被清空（空目录须有 .gitkeep）
	@uv run python -c "import pathlib,sys;ds=[p for p in map(pathlib.Path,['docs/adr','docs/requirements','docs/_static']) if p.is_dir()];bad=[str(p) for p in ds if not any(p.iterdir())];[print('gitkeep-check: 空目录缺少 .gitkeep -> '+b) for b in bad];print('gitkeep-check: 通过') if not bad else None;sys.exit(1 if bad else 0)"

adr-check: ## 校验 ADR 编号/命名与索引登记
	@uv run python -c "import pathlib,re,sys;d=pathlib.Path('docs/adr');fs=[p for p in sorted(d.glob('*.md')) if p.name!='README.md'] if d.is_dir() else [];ns=[p.name for p in fs];idx=(d/'README.md').read_text(encoding='utf-8') if (d/'README.md').is_file() else '';dups=sorted({n[:4] for n in ns if sum(m[:4]==n[:4] for m in ns)>1});bad=[f'{n}: 文件名应为 NNNN-<topic>.md' for n in ns if not re.fullmatch(r'\d{4}-[\w-]+\.md',n)]+[f'编号 {x} 重复' for x in dups]+(['docs/adr/README.md 缺失'] if fs and not (d/'README.md').is_file() else [])+[f'{n}: 未登记到 docs/adr/README.md 索引' for n in ns if n not in idx];[print('adr-check: '+b) for b in bad];print(f'adr-check: 通过 ({len(fs)} ADR)') if not bad else None;sys.exit(1 if bad else 0)"

check-docs: gitkeep-check adr-check constraint-check ## L0 文档门禁（gitkeep + adr + 约束台账）
check-fast: gitkeep-check adr-check constraint-check lint typecheck ## L1 配置/内环门禁（≤5s：gitkeep + adr + 台账 + ruff + pyrefly）
flow: check-fast test ## L2 全量门禁（收尾 / 离线用；日常内环用 make go）

go: check-fast ## 日常内环：F0 + 只跑本次改动相关的测试（收窄失败退 3，转 make flow）
	@uv run python scripts/verify_changed.py --strict-targeted

verify-changed: ## 定向验证：只跑与 git 改动相关的测试（BASE=origin/main 对比远端）
	@uv run python scripts/verify_changed.py --base $(BASE)

verify-changed-plan: ## 只看定向验证计划，不跑测试（BASE / --dry-run）
	@uv run python scripts/verify_changed.py --base $(BASE) --dry-run

retest: ## 只重跑上一轮失败（空缓存时显式回退全量）
	@uv run python scripts/retest.py $(PYTEST_EXTRA)

preflight: ## 开工前体检：环境 + 脏工作区 + 上一轮失败 + F0 门禁（≤5s）
	@uv run python scripts/preflight.py

constraint-check: ## 校验硬约束台账（编号唯一 / ADR 与 make 引用可解析 / H# 无悬空）
	@uv run python scripts/check_constraints.py

adr-find: ## 按关键词检索 ADR，只回命中行（Q=<关键词>）
	@test -n "$(Q)" || { echo "usage: make adr-find Q=<关键词>"; exit 1; }
	@uv run python scripts/adr_find.py --grep "$(Q)"

bench-filescan: ## filescan 性能基准（与基线比对，回归时非零退出）
	uv run python tests/apps/filescan/bench_filescan.py --check

bench-startup: ## CLI 启动性能基准（冷/热启动，与基线比对，回归时非零退出）
	uv run python tests/cli/bench_startup.py --check

check: check-fast typecheck-ci cov ## 全量门禁（check-fast + typecheck-ci + cov）

prek: ## Run pre-commit hooks on all files (prek)
	uv run prek run -a

BUMP_PART := $(filter-out bump,$(MAKECMDGOALS))

bump: ## Bump version (default patch, usage: make bump [minor|major])
	@uvx bump-my-version bump $(if $(BUMP_PART),$(firstword $(BUMP_PART)),patch) --tag
	uv sync --extra dev
	git add uv.lock
	-git diff --cached --quiet || git commit -m "chore: sync uv.lock after version bump"

patch minor major:
	@:

push: ## Push code to all remotes (continues on failure, non-zero exit if any failed)
	@uv run python -c "import subprocess as sp,sys; remotes='$(REMOTES)'.split(); failed=[]; [failed.append(r) for r in remotes if print(f'Pushing {r}...',flush=True) or sp.run(['git','push',r]).returncode or sp.run(['git','push',r,'--tags']).returncode]; print('Failed remotes: '+', '.join(failed) if failed else 'All remotes pushed.'); sys.exit(1 if failed else 0)"

