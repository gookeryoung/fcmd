---
name: env
description: 'Use when maintaining fcmd build/CI/dev environment: .cnb.yml, .github/workflows, .ide/, scripts/, pyproject.toml, docs/development.md. Keep them reproducible and mutually consistent.'
---

# 环境（env）

## 写入范围

`.cnb.yml`、`.github/workflows/`、`.ide/`、`scripts/`、`pyproject.toml`、`docs/development.md`

## 步骤

1. **改环境必须同步**：`.cnb.yml` / `.ide/Dockerfile` / `scripts/ci/*.sh` / `docs/development.md`
   任一处改动都要同步其余，保持云原生开发与本地行为一致。
2. **脚本要能两边跑**：Windows（Git Bash）与 Linux 都可执行；不写死平台路径。
3. **幂等**：构建与初始化脚本重跑应跳过已完成步骤；失败要给出可执行的下一步。
4. **不削弱校验**：不为了让流水线变绿而跳过检查、放宽阈值或注释断言。
5. **wheel 只走一条路**：构建入口是 `fcmd release --ci wheel`（本地 `make wheel` 调同一逻辑），
   解释器由 uv 提供；musl 流水线例外（Alpine 无 uv，由 `build-wheel-musl.sh` 装 maturin 后调同一个 CLI 阶段），
   不要另写一份 maturin 参数。
6. **`.cnb.yml` 的 stage 脚本只写一条命令**：CNB Runner 会把同一 stage 的多个 script 项拼成
   一段 shell，跨项 `&&` 会报语法错误；多行步骤写进 `scripts/ci/*.sh`。

## 需要先问人

- 修改 `.cnb.yml` 的 runner 规格、镜像、发布流水线或缓存策略；
- 新增第三方依赖（尤其影响启动时间或 wheel 体积的）；
- 新增网络请求、引入后台服务、改变 PyPI / Release 的发布归属。

## 停止条件

- 环境配置可复现，且 `make doctor` 与 `make preflight` 在目标平台上通过；
- 文档已同步，验证命令与真实结果已汇报。