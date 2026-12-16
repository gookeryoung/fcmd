#!/usr/bin/env python3
"""fcmd 性能基线：构建 release 二进制，在临时目录里跑固定场景并输出 JSON。

只依赖 Python 标准库，不联网、不写真实 ~/.fcmd（ADR 0029）。
用法：
  python3 scripts/ci/bench.py [--runs N] [--scenarios a,b] [--out FILE] [--json]
  python3 scripts/ci/bench.py --compare BASELINE.json [--runs N] [--scenarios a,b] [--json]
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import os
import platform
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SCHEMA_VERSION = "fcmd-bench/1"
COMPARE_SCHEMA_VERSION = "fcmd-bench-compare/1"
ROOT = Path(__file__).resolve().parents[2]
DEFAULT_RUNS = 21
WARMUP_RUNS = 1
STARTUP_SCENARIOS = {"version", "info_json", "schema_json"}
ALL_SCENARIOS = [
    "version",
    "info_json",
    "schema_json",
    "hash_4m",
    "json_check_1m",
    "search_content",
    "yaml_to_json",
]
THRESHOLDS = {
    True: {"ratio": 1.5, "delta_ms": 5.0},
    False: {"ratio": 1.3, "delta_ms": 20.0},
}


def eprint(message: str) -> None:
    print(message, file=sys.stderr)


def build_binary() -> Path:
    eprint("构建 release 二进制（cargo build --release -p fcmd-cli）…")
    proc = subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "-p",
            "fcmd-cli",
            "--message-format=json",
        ],
        cwd=ROOT,
        text=True,
        capture_output=True,
    )
    if proc.returncode != 0:
        if proc.stderr:
            eprint(proc.stderr.rstrip())
        raise SystemExit(proc.returncode or 1)
    binary = None
    for line in proc.stdout.splitlines():
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if message.get("reason") != "compiler-artifact":
            continue
        target = message.get("target") or {}
        kinds = target.get("kind") or []
        executable = message.get("executable")
        if "bin" in kinds and target.get("name") == "fcmd" and executable:
            binary = Path(executable)
    if binary is None or not binary.is_file():
        raise SystemExit("找不到 cargo 构建出的 fcmd release 二进制")
    return binary


def make_fixtures(tmp: Path) -> dict[str, Path]:
    fixtures = tmp / "fixtures"
    fixtures.mkdir()

    # 4 MiB 固定二进制输入，SHA-256 吞吐测量。
    hash_file = fixtures / "hash_4m.bin"
    pattern = b"fcmd-benchmark-0123456789abcdef\n"
    size = 4 * 1024 * 1024
    full, remainder = divmod(size, len(pattern))
    with hash_file.open("wb") as handle:
        handle.write(pattern * full)
        handle.write(pattern[:remainder])

    # 约 1 MiB 的合法 JSON，json --check 解析开销。
    json_file = fixtures / "json_check_1m.json"
    item = "x" * 64
    count = (1024 * 1024 - 2) // (len(item) + 3)
    payload = "[" + ",".join('"' + item + '"' for _ in range(count)) + "]"
    json_file.write_text(payload, encoding="utf-8")

    # 500 个文件 × 20 行，其中每 50 个文件有一处 needle 命中。
    search_dir = fixtures / "search"
    search_dir.mkdir()
    for index in range(500):
        lines = [f"line {line:02d} of file {index:03d}" for line in range(20)]
        if index % 50 == 0:
            lines[9] = f"needle {index}"
        (search_dir / f"file_{index:03d}.txt").write_text(
            "\n".join(lines) + "\n", encoding="utf-8"
        )

    # 约 200 行 YAML，yaml to-json 解析与序列化开销。
    yaml_file = fixtures / "yaml_200.yaml"
    yaml_lines = ["name: bench", "items:"]
    for index in range(99):
        yaml_lines.append(f"  - id: {index}")
        yaml_lines.append(f'    value: "v{index:03d}"')
    yaml_file.write_text("\n".join(yaml_lines) + "\n", encoding="utf-8")

    return {
        "hash": hash_file,
        "json": json_file,
        "search": search_dir,
        "yaml": yaml_file,
    }


def build_scenarios(fixtures: dict[str, Path]) -> list[dict]:
    return [
        {
            "id": "version",
            "args": ["--version"],
            "command": ["fcmd", "--version"],
        },
        {
            "id": "info_json",
            "args": ["info", "--json"],
            "command": ["fcmd", "info", "--json"],
        },
        {
            "id": "schema_json",
            "args": ["schema", "--json"],
            "command": ["fcmd", "schema", "--json"],
        },
        {
            "id": "hash_4m",
            "args": ["hash", str(fixtures["hash"]), "--json"],
            "command": ["fcmd", "hash", "<fixture>/hash_4m.bin", "--json"],
        },
        {
            "id": "json_check_1m",
            "args": ["json", "--check", str(fixtures["json"]), "--json"],
            "command": ["fcmd", "json", "--check", "<fixture>/json_check_1m.json", "--json"],
        },
        {
            "id": "search_content",
            "args": ["search", "content", str(fixtures["search"]), "needle", "--json"],
            "command": ["fcmd", "search", "content", "<fixture>/search", "needle", "--json"],
        },
        {
            "id": "yaml_to_json",
            "args": ["yaml", "to-json", str(fixtures["yaml"]), "--json"],
            "command": ["fcmd", "yaml", "to-json", "<fixture>/yaml_200.yaml", "--json"],
        },
    ]


def make_environment(tmp: Path) -> dict[str, str]:
    home = tmp / "home"
    home.mkdir(exist_ok=True)
    env = os.environ.copy()
    env["FCMD_HOME"] = str(home)
    for key in ("FCMD_OUTPUT", "NO_COLOR", "CLICOLOR_FORCE", "COLUMNS"):
        env.pop(key, None)
    return env


def run_once(binary: Path, args: list[str], cwd: Path, env: dict[str, str]) -> int:
    started = time.perf_counter_ns()
    proc = subprocess.run(
        [str(binary), *args],
        cwd=cwd,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        text=False,
    )
    elapsed = time.perf_counter_ns() - started
    if proc.returncode != 0:
        detail = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"场景命令失败（退出 {proc.returncode}）：{detail}")
    return elapsed


def percentile_nearest_rank(sorted_values: list[int], percent: int) -> int:
    rank = max(1, math.ceil(percent / 100 * len(sorted_values)))
    return sorted_values[min(rank, len(sorted_values)) - 1]


def measure_scenario(
    binary: Path,
    scenario: dict,
    runs: int,
    cwd: Path,
    env: dict[str, str],
) -> dict:
    for _ in range(WARMUP_RUNS):
        run_once(binary, scenario["args"], cwd, env)
    samples: list[int] = []
    for _ in range(runs):
        samples.append(run_once(binary, scenario["args"], cwd, env))
    ordered = sorted(samples)
    return {
        "id": scenario["id"],
        "command": scenario["command"],
        "runs": runs,
        "warmup": WARMUP_RUNS,
        "median_ms": round(statistics.median(samples) / 1_000_000, 3),
        "p95_ms": round(percentile_nearest_rank(ordered, 95) / 1_000_000, 3),
    }


def first_line(command: list[str]) -> str:
    proc = subprocess.run(command, text=True, capture_output=True)
    if proc.returncode != 0:
        raise RuntimeError(f"命令失败：{' '.join(command)}：{proc.stderr.strip()}")
    return proc.stdout.strip()


def rust_arch() -> str:
    machine = platform.machine().lower()
    mapping = {"amd64": "x86_64", "arm64": "aarch64", "x86": "i686"}
    return mapping.get(machine, machine)


def get_metadata(binary: Path) -> dict:
    version_text = first_line([str(binary), "--version"])
    parts = version_text.split()
    fcmd_version = parts[1] if len(parts) >= 2 else version_text
    rustc_text = first_line(["rustc", "--version"])
    rustc_parts = rustc_text.split()
    rustc_short = " ".join(rustc_parts[:2]) if len(rustc_parts) >= 2 else rustc_text
    return {
        "os": platform.system().lower(),
        "arch": rust_arch(),
        "rustc": rustc_short,
        "fcmd_version": fcmd_version,
    }


def parse_scenarios(raw: str | None) -> list[str]:
    if not raw:
        return list(ALL_SCENARIOS)
    requested = [item.strip() for item in raw.split(",") if item.strip()]
    if not requested:
        raise ValueError("--scenarios 不能为空")
    unknown = [item for item in requested if item not in ALL_SCENARIOS]
    if unknown:
        raise ValueError(
            f"未知场景：{', '.join(unknown)}（可选：{', '.join(ALL_SCENARIOS)}）"
        )
    return requested


def collect_result(binary: Path, runs: int, scenario_ids: list[str]) -> dict:
    with tempfile.TemporaryDirectory(prefix="fcmd-bench-") as raw_tmp:
        tmp = Path(raw_tmp)
        fixtures = make_fixtures(tmp)
        env = make_environment(tmp)
        scenarios = [
            item
            for item in build_scenarios(fixtures)
            if item["id"] in scenario_ids
        ]
        measured = []
        for scenario in scenarios:
            try:
                measured.append(
                    measure_scenario(binary, scenario, runs, tmp, env)
                )
            except RuntimeError as error:
                raise RuntimeError(f"{scenario['id']}: {error}") from error
        metadata = get_metadata(binary)
        result = {
            "schema_version": SCHEMA_VERSION,
            "generated_at": dt.datetime.now(dt.timezone.utc)
            .replace(microsecond=0)
            .isoformat()
            .replace("+00:00", "Z"),
            "os": metadata["os"],
            "arch": metadata["arch"],
            "rustc": metadata["rustc"],
            "fcmd_version": metadata["fcmd_version"],
            "binary_bytes": binary.stat().st_size,
            "scenarios": measured,
        }
        return result


def command_text(command: list[str]) -> str:
    return " ".join(command)


def print_human(result: dict) -> None:
    print(
        f"fcmd {result['fcmd_version']} · {result['os']}/{result['arch']} · "
        f"{result['rustc']} · binary {result['binary_bytes']} bytes"
    )
    print(f"{'scenario':<16} {'median':>10} {'p95':>10}  command")
    for scenario in result["scenarios"]:
        print(
            f"{scenario['id']:<16} "
            f"{scenario['median_ms']:>8.3f} ms {scenario['p95_ms']:>8.3f} ms  "
            f"{command_text(scenario['command'])}"
        )


def write_json(path: Path, payload: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        json.dumps(payload, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )


def load_baseline(path: Path) -> dict:
    try:
        payload = json.loads(path.read_text(encoding="utf-8"))
    except OSError as error:
        raise SystemExit(f"读不了基线 {path}：{error}")
    except json.JSONDecodeError as error:
        raise SystemExit(f"基线 {path} 不是合法 JSON：{error}")
    if payload.get("schema_version") != SCHEMA_VERSION:
        raise SystemExit(
            f"基线 {path} 的 schema_version 不是 {SCHEMA_VERSION}：" 
            f"{payload.get('schema_version')!r}"
        )
    return payload


def compare_results(baseline: dict, current: dict) -> tuple[list[str], list[dict]]:
    metadata_fields = ["os", "arch", "rustc", "fcmd_version"]
    mismatches = [
        f"{field}: 基线 {baseline.get(field)!r} ≠ 当前 {current.get(field)!r}"
        for field in metadata_fields
        if baseline.get(field) != current.get(field)
    ]
    if mismatches:
        raise EnvironmentError(
            "环境元数据不一致，拒绝比较：\n  " + "\n  ".join(mismatches)
        )
    baseline_by_id = {item["id"]: item for item in baseline.get("scenarios", [])}
    rows: list[dict] = []
    regressions: list[str] = []
    for item in current["scenarios"]:
        base = baseline_by_id.get(item["id"])
        if base is None:
            raise EnvironmentError(f"基线里缺少场景 {item['id']}，无法比较")
        base_median = float(base["median_ms"])
        cur_median = float(item["median_ms"])
        delta = cur_median - base_median
        ratio = cur_median / base_median if base_median > 0 else float("inf")
        threshold = THRESHOLDS[item["id"] in STARTUP_SCENARIOS]
        regressed = (
            cur_median > base_median * threshold["ratio"]
            and delta >= threshold["delta_ms"]
        )
        if regressed:
            regressions.append(item["id"])
        rows.append(
            {
                "id": item["id"],
                "baseline_median_ms": base_median,
                "current_median_ms": cur_median,
                "delta_ms": round(delta, 3),
                "ratio": round(ratio, 3),
                "regression": regressed,
            }
        )
    return regressions, rows


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="fcmd 性能基线")
    parser.add_argument("--runs", type=int, default=DEFAULT_RUNS, help="正式采样次数（默认 21）")
    parser.add_argument("--scenarios", default=None, help="逗号分隔的场景 id")
    parser.add_argument("--out", type=Path, default=None, help="写入结果 JSON 的路径")
    parser.add_argument("--compare", type=Path, default=None, help="对比基线 JSON")
    parser.add_argument("--json", action="store_true", help="结果 JSON 输出到 stdout")
    args = parser.parse_args(argv)

    if args.runs < 1:
        eprint("--runs 必须 >= 1")
        return 2
    try:
        scenario_ids = parse_scenarios(args.scenarios)
    except ValueError as error:
        eprint(str(error))
        return 2

    try:
        binary = build_binary()
        result = collect_result(binary, args.runs, scenario_ids)
    except RuntimeError as error:
        eprint(f"性能基线失败：{error}")
        return 1

    if args.compare is not None:
        baseline = load_baseline(args.compare)
        try:
            regressions, rows = compare_results(baseline, result)
        except EnvironmentError as error:
            eprint(str(error))
            return 2
        comparison = {
            "schema_version": COMPARE_SCHEMA_VERSION,
            "baseline": str(args.compare),
            "environment_match": True,
            "regressions": regressions,
            "scenarios": rows,
        }
        if args.json:
            payload = {"comparison": comparison, "current": result}
            print(json.dumps(payload, ensure_ascii=False, indent=2))
        else:
            print(f"对比基线：{args.compare}")
            print(
                f"环境匹配：{result['os']}/{result['arch']} · "
                f"{result['rustc']} · fcmd {result['fcmd_version']}"
            )
            for row in rows:
                status = "REGRESSION" if row["regression"] else "ok"
                print(
                    f"{row['id']:<16} "
                    f"{row['baseline_median_ms']:>8.3f} ms -> "
                    f"{row['current_median_ms']:>8.3f} ms "
                    f"({row['delta_ms']:+.3f} ms, x{row['ratio']:.2f}) {status}"
                )
            if regressions:
                print(f"结论：检测到 {len(regressions)} 项回归：{', '.join(regressions)}")
            else:
                print("结论：无回归")
        if args.out is not None:
            write_json(args.out, {"comparison": comparison, "current": result})
        return 1 if regressions else 0

    if args.out is not None:
        write_json(args.out, result)
    if args.json:
        print(json.dumps(result, ensure_ascii=False, indent=2))
    else:
        print_human(result)
    return 0


if __name__ == "__main__":
    sys.exit(main())