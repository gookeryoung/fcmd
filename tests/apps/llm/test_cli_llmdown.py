"""llmdown 工具测试。

覆盖：
- 工具注册与 search / info / local / files / mirror / download 子命令
- ModelScope 搜索 / 详情 / 清单解析与错误映射
- 本地模型扫描与删除、文件过滤、URL 构造、源自动选优
- 下载：新建、Range 续传、服务端忽略 Range、兜底源、sha256 与大小校验
- download_files 的已存在跳过、进度回调、取消与并发下载
"""

from __future__ import annotations

import hashlib
from datetime import datetime
from email.message import Message
from pathlib import Path
from typing import Any
from urllib.error import HTTPError, URLError

import pytest

import fcmd as fx
from fcmd.apps.llm import llmdown
from fcmd.apps.llm.llmdown import (
    MODEL_SERIES_RANKING,
    DownloadCancelled,
    ModelFile,
    ModelInfo,
    ModelSearch,
    ModelSummary,
    ModelTask,
    ModelToolError,
    ProgressEvent,
    SourceSelection,
    _download_one,
    _normalize_repo,
    _ReporterProgress,
    _summary_from_item,
    delete_local_model,
    download_files,
    fetch_files,
    fetch_model_info,
    fetch_tasks,
    file_url,
    filter_by_series,
    filter_files,
    find_quant_option,
    format_timestamp,
    model_series,
    quant_options,
    scan_local_models,
    search_models,
    select_download_files,
    select_source,
    series_matches,
    series_options,
    series_rank,
    sort_by_popularity,
)
from fcmd.core.toolkit import _TOOL_REGISTRY, run_tool
from fcmd.infras.net import UrlProbe


# ---------------------------------------------------------------------- #
# 假响应 / 假进度
# ---------------------------------------------------------------------- #
class _FakeResponse:
    """最小 urllib 响应替身：按 size 分块返回 payload。"""

    def __init__(self, payload: bytes, status: int = 200) -> None:
        self._payload = payload
        self._offset = 0
        self.status = status

    def read(self, size: int = -1) -> bytes:
        if size is None or size < 0:
            chunk = self._payload[self._offset :]
        else:
            chunk = self._payload[self._offset : self._offset + size]
        self._offset += len(chunk)
        return chunk

    def __enter__(self) -> _FakeResponse:
        return self

    def __exit__(self, *args: object) -> bool:
        return False


class _ProgressStub:
    """rich Progress 替身：记录任务创建 / 更新 / 移除。"""

    def __init__(self) -> None:
        self.tasks: list[dict[str, Any]] = []
        self.updates: list[tuple[Any, dict[str, Any]]] = []
        self.removed: list[Any] = []

    def add_task(self, description: str, **kwargs: Any) -> int:
        self.tasks.append({"description": description, **kwargs})
        return len(self.tasks) - 1

    def update(self, task: Any, **kwargs: Any) -> None:
        self.updates.append((task, kwargs))

    def remove_task(self, task: Any) -> None:
        self.removed.append(task)


def _json_urlopen(payload: Any, status: int = 200) -> Any:
    """返回固定 JSON 的 urlopen 替身。"""
    import json

    raw = json.dumps(payload).encode()

    def _urlopen(req: object, timeout: float = 30) -> _FakeResponse:
        return _FakeResponse(raw, status)

    return _urlopen


def _download_urlopen(payload_by_url: dict[str, bytes], status: int = 200, seen: list[Any] | None = None) -> Any:
    """按 URL 返回二进制内容的 urlopen 替身。"""

    def _urlopen(req: Any, timeout: float = 60) -> _FakeResponse:
        if seen is not None:
            seen.append(req)
        return _FakeResponse(payload_by_url[req.full_url], status)

    return _urlopen


def _probe(url: str, ok: bool = True, throughput: float = 100.0) -> UrlProbe:
    """构造测速结果。"""
    return UrlProbe(url, ok, 10.0 if ok else 0.0, throughput, 131072 if ok else 0, "" if ok else "超时")


# ---------------------------------------------------------------------- #
# 注册与清单解析
# ---------------------------------------------------------------------- #
class TestRegistration:
    def test_registered(self) -> None:
        assert "llmdown" in _TOOL_REGISTRY

    def test_subcommands(self) -> None:
        subs = fx.list_subcommands("llmdown")
        assert {"files", "mirror", "download"} <= set(subs)


class TestFetchFiles:
    def test_modelscope_parse(self, monkeypatch: pytest.MonkeyPatch) -> None:
        payload = {
            "Data": {
                "Files": [
                    {"Path": "b/model.safetensors", "Size": 100, "Type": "blob", "Sha256": "ABC"},
                    {"Path": "docs", "Size": 0, "Type": "tree"},
                ]
            }
        }
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen(payload))
        files = fetch_files("Qwen/demo", "modelscope")
        assert files == [ModelFile("b/model.safetensors", 100, "ABC")]

    def test_hf_parse_uses_lfs_sha256(self, monkeypatch: pytest.MonkeyPatch) -> None:
        payload = [
            {"path": "a.safetensors", "size": 10, "type": "file", "lfs": {"oid": "CD"}},
            {"path": "b.json", "size": 2, "type": "file", "oid": "sha1"},
            {"path": "sub", "type": "directory"},
        ]
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen(payload))
        files = fetch_files("Qwen/demo", "hf-mirror")
        assert files == [ModelFile("a.safetensors", 10, "CD"), ModelFile("b.json", 2, "")]

    def test_http_error_mapped(self, monkeypatch: pytest.MonkeyPatch) -> None:
        def _raise(req: object, timeout: float = 30) -> Any:
            raise HTTPError("https://example.com", 404, "Not Found", Message(), None)

        monkeypatch.setattr("urllib.request.urlopen", _raise)
        with pytest.raises(ModelToolError, match="HTTP 404"):
            fetch_files("Qwen/demo", "modelscope")

    def test_network_error_mapped(self, monkeypatch: pytest.MonkeyPatch) -> None:
        def _raise(req: object, timeout: float = 30) -> Any:
            raise URLError("dns failure")

        monkeypatch.setattr("urllib.request.urlopen", _raise)
        with pytest.raises(ModelToolError, match="清单请求失败"):
            fetch_files("Qwen/demo", "hf-mirror")

    def test_invalid_json_mapped(self, monkeypatch: pytest.MonkeyPatch) -> None:
        def _urlopen(req: object, timeout: float = 30) -> _FakeResponse:
            return _FakeResponse(b"<html>")

        monkeypatch.setattr("urllib.request.urlopen", _urlopen)
        with pytest.raises(ModelToolError, match="合法 JSON"):
            fetch_files("Qwen/demo", "modelscope")

    def test_empty_manifest_rejected(self, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen({"Data": {"Files": []}}))
        with pytest.raises(ModelToolError, match="没有文件"):
            fetch_files("Qwen/demo", "modelscope")

    def test_modelscope_format_error_mapped(self, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen({"Message": "boom"}))
        with pytest.raises(ModelToolError, match="格式异常: boom"):
            fetch_files("Qwen/demo", "modelscope")

    def test_modelscope_skips_invalid_entries(self, monkeypatch: pytest.MonkeyPatch) -> None:
        payload = {
            "Data": {
                "Files": [
                    "not-a-dict",
                    {"Path": "dir", "Type": "tree"},
                    {"Name": "by-name.bin", "Size": 3, "Type": "blob"},
                    {"Path": "", "Size": 0, "Type": "blob"},
                ]
            }
        }
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen(payload))
        assert fetch_files("Qwen/demo", "modelscope") == [ModelFile("by-name.bin", 3, "")]

    def test_hf_format_error_mapped(self, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen({"data": []}))
        with pytest.raises(ModelToolError, match="格式异常"):
            fetch_files("Qwen/demo", "hf-mirror")

    def test_hf_skips_invalid_entries(self, monkeypatch: pytest.MonkeyPatch) -> None:
        payload = [
            "not-a-dict",
            {"path": "sub", "type": "directory"},
            {"path": "", "type": "file"},
            {"path": "ok.bin", "size": 4, "type": "file", "lfs": None},
        ]
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen(payload))
        assert fetch_files("Qwen/demo", "hf-mirror") == [ModelFile("ok.bin", 4, "")]


# ---------------------------------------------------------------------- #
# 辅助函数
# ---------------------------------------------------------------------- #
class TestHelpers:
    def test_normalize_repo(self) -> None:
        assert _normalize_repo(" /Qwen/demo/ ") == "Qwen/demo"
        with pytest.raises(ModelToolError, match="<组织>/<模型>"):
            _normalize_repo("demo")
        with pytest.raises(ModelToolError, match="<组织>/<模型>"):
            _normalize_repo("a/b/c")

    def test_file_url_encodes_path(self) -> None:
        url = file_url("Qwen/demo", "hf-mirror", None, "sub/a b.bin")
        assert url == "https://hf-mirror.com/Qwen/demo/resolve/main/sub/a%20b.bin"
        url = file_url("Qwen/demo", "modelscope", "v1", "config.json")
        assert url == "https://www.modelscope.cn/models/Qwen/demo/resolve/v1/config.json"

    def test_filter_files(self) -> None:
        files = [ModelFile("a.safetensors", 1), ModelFile("b.json", 2), ModelFile("README.md", 3)]
        assert [f.path for f in filter_files(files, ["*.safetensors"])] == ["a.safetensors"]
        assert [f.path for f in filter_files(files, exclude=["*.md"])] == ["a.safetensors", "b.json"]
        assert filter_files(files, ["*.bin"]) == []

    def test_quant_options_group_shards_and_mmproj(self) -> None:
        files = [
            ModelFile("org/model-UD-Q4_K_XL-00001-of-00002.gguf", 10),
            ModelFile("org/model-UD-Q4_K_XL-00002-of-00002.gguf", 10),
            ModelFile("org/model-Q5_K_M.gguf", 20),
            ModelFile("org/mmproj-F16.gguf", 3),
            ModelFile("README.md", 1),
        ]
        options = {option.label: option for option in quant_options(files)}
        assert set(options) == {"UD-Q4_K_XL", "Q5_K_M"}
        ud = options["UD-Q4_K_XL"]
        assert ud.dynamic is True
        assert ud.shards == 2
        assert {file.path for file in ud.files} == {
            "org/model-UD-Q4_K_XL-00001-of-00002.gguf",
            "org/model-UD-Q4_K_XL-00002-of-00002.gguf",
            "org/mmproj-F16.gguf",
        }

    def test_quant_options_include_companion_weights(self) -> None:
        files = [
            ModelFile("split_files/diffusion_models/model-Q4_K_M.gguf", 10),
            ModelFile("split_files/vae/ae.safetensors", 3),
            ModelFile("split_files/text_encoders/clip_l.safetensors", 4),
            ModelFile("split_files/diffusion_models/model.safetensors", 100),
            ModelFile("split_files/loras/style.safetensors", 5),
        ]
        (option,) = quant_options(files)
        assert [file.path for file in option.files] == [
            "split_files/diffusion_models/model-Q4_K_M.gguf",
            "split_files/text_encoders/clip_l.safetensors",
            "split_files/vae/ae.safetensors",
        ]
        assert option.total_size == 17
        # 显式量化下载与默认下载都带上组件权重。
        selected = select_download_files(files, quant="Q4_K_M")
        assert {file.path for file in selected} == {file.path for file in option.files}

    def test_select_download_files_defaults_to_whole_repo(self) -> None:
        files = [
            ModelFile("model-UD-Q4_K_XL.gguf", 10),
            ModelFile("model-Q5_K_M.gguf", 20),
            ModelFile("split_files/vae/ae.safetensors", 3),
        ]
        selected = select_download_files(files, quant="UD-Q4_K_XL")
        # 量化选项带上了同仓库的 VAE 组件。
        assert [file.path for file in selected] == [
            "model-UD-Q4_K_XL.gguf",
            "split_files/vae/ae.safetensors",
        ]
        # 未指定量化 / 文件时默认整仓，避免漏掉配置、分词器等文件。
        assert [file.path for file in select_download_files(files)] == [file.path for file in files]
        assert [file.path for file in select_download_files(files, all_quants=True)] == [file.path for file in files]
        assert [file.path for file in select_download_files(files, include=["*.gguf"])] == [
            "model-UD-Q4_K_XL.gguf",
            "model-Q5_K_M.gguf",
        ]

    def test_describe_selection_includes_probe_throughput(self) -> None:
        probes = (_probe("https://hf-mirror.com/a.bin", throughput=102400), _probe("https://x/ms", ok=False))
        selection = llmdown.SourceSelection("hf-mirror", (), "modelscope", probes)
        text = llmdown.describe_selection(selection)
        assert "选用源 hf-mirror" in text
        assert "100.0 MB/s" in text
        assert "modelscope 不可用" not in text  # 主机名不在已知表时显示原始 host
        assert "失败回退 modelscope" in text

    def test_find_quant_option_falls_back_to_same_family(self) -> None:
        options = quant_options([ModelFile("model-UD-Q4_K_XL.gguf", 10)])
        assert find_quant_option(options, "Q4_K_M") is options[0]


# ---------------------------------------------------------------------- #
# 源选择
# ---------------------------------------------------------------------- #
class TestSelectSource:
    def test_explicit_source(self, monkeypatch: pytest.MonkeyPatch) -> None:
        files = [ModelFile("a.bin", 1)]
        monkeypatch.setattr(llmdown, "fetch_files", lambda *a, **k: files)
        selection = select_source("Qwen/demo", "modelscope")
        assert selection.source == "modelscope"
        assert selection.fallback is None
        assert selection.probes == ()
        assert selection.files == tuple(files)

    def test_auto_single_available(self, monkeypatch: pytest.MonkeyPatch) -> None:
        files = [ModelFile("a.bin", 1)]

        def _fetch(repo: str, source: str, revision: str | None = None) -> list[ModelFile]:
            if source == "hf-mirror":
                raise ModelToolError("不存在")
            return files

        monkeypatch.setattr(llmdown, "fetch_files", _fetch)
        selection = select_source("Qwen/demo")
        assert selection.source == "modelscope"
        assert selection.fallback is None

    def test_auto_all_failed(self, monkeypatch: pytest.MonkeyPatch) -> None:
        def _fetch(*a: Any, **k: Any) -> list[ModelFile]:
            raise ModelToolError("不可用")

        monkeypatch.setattr(llmdown, "fetch_files", _fetch)
        with pytest.raises(ModelToolError, match="所有源均不可用"):
            select_source("Qwen/demo")

    def test_auto_probe_picks_faster(self, monkeypatch: pytest.MonkeyPatch) -> None:
        ms_files = [ModelFile("a.bin", 100)]
        hf_files = [ModelFile("a.bin", 100)]

        def _fetch(repo: str, source: str, revision: str | None = None) -> list[ModelFile]:
            return ms_files if source == "modelscope" else hf_files

        monkeypatch.setattr(llmdown, "fetch_files", _fetch)
        monkeypatch.setattr(
            llmdown,
            "_probe_sources",
            lambda *a, **k: [
                ("hf-mirror", _probe("https://hf-mirror.com/a", throughput=900)),
                ("modelscope", _probe("https://www.modelscope.cn/a", throughput=100)),
            ],
        )
        selection = select_source("Qwen/demo")
        assert selection.source == "hf-mirror"
        assert selection.fallback == "modelscope"
        assert len(selection.probes) == 2

    def test_auto_no_common_file(self, monkeypatch: pytest.MonkeyPatch) -> None:
        def _fetch(repo: str, source: str, revision: str | None = None) -> list[ModelFile]:
            return [ModelFile(f"{source}.bin", 1)]

        monkeypatch.setattr(llmdown, "fetch_files", _fetch)
        monkeypatch.setattr(llmdown, "_probe_sources", lambda *a, **k: [])
        selection = select_source("Qwen/demo")
        assert selection.source == "modelscope"
        assert selection.fallback == "hf-mirror"
        assert selection.probes == ()

    def test_probe_sources_uses_common_largest_file(self, monkeypatch: pytest.MonkeyPatch) -> None:
        manifests = {
            "modelscope": [ModelFile("small.bin", 1), ModelFile("big.bin", 500)],
            "hf-mirror": [ModelFile("big.bin", 500), ModelFile("other.bin", 9)],
        }
        probed: list[str] = []

        def _probe_mirrors(urls: list[str], timeout: float = 5, user_agent: str = "") -> list[UrlProbe]:
            probed.extend(urls)
            return [_probe(url, throughput=float(index + 1) * 10) for index, url in enumerate(urls)]

        monkeypatch.setattr("fcmd.infras.net.probe_mirrors", _probe_mirrors)
        result = llmdown._probe_sources("Qwen/demo", manifests, None, 3.0)

        assert [source for source, _ in result] == ["modelscope", "hf-mirror"]
        assert len(probed) == 2
        assert all("big.bin" in url for url in probed)


class TestPrintSelection:
    def test_reports_unavailable_probe(self, capsys: pytest.CaptureFixture[str]) -> None:
        probes = (_probe("https://hf-mirror.com/a", ok=False),)
        llmdown._print_selection(SourceSelection("modelscope", (ModelFile("a.bin", 1),), None, probes))
        out = capsys.readouterr().out
        assert "不可用（超时）" in out
        assert "选用源" in out


# ---------------------------------------------------------------------- #
# 单文件下载
# ---------------------------------------------------------------------- #
class TestDownloadOne:
    def test_fresh_download(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"hello world"
        seen: list[Any] = []
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin": content}, seen=seen),
        )
        file = ModelFile("a.bin", len(content), hashlib.sha256(content).hexdigest())
        final = tmp_path / "a.bin"
        selection = SourceSelection("modelscope", (file,))
        progress = _ProgressStub()
        _download_one("Qwen/demo", file, final, llmdown._part_path(final), selection, None, True, progress, 0, 1)

        assert final.read_bytes() == content
        assert not llmdown._part_path(final).exists()
        assert seen[0].get_header("Range") is None
        assert progress.removed  # 校验任务已移除

    def test_resume_with_range(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"hello world"
        final = tmp_path / "a.bin"
        part = llmdown._part_path(final)
        part.write_bytes(content[:6])
        seen: list[Any] = []
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen(
                {"https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin": content[6:]}, 206, seen
            ),
        )
        file = ModelFile("a.bin", len(content), hashlib.sha256(content).hexdigest())
        selection = SourceSelection("modelscope", (file,))
        _download_one("Qwen/demo", file, final, part, selection, None, True, _ProgressStub(), 0, 1)

        assert final.read_bytes() == content
        assert seen[0].get_header("Range") == "bytes=6-"

    def test_server_ignores_range_restarts(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"hello world"
        final = tmp_path / "a.bin"
        part = llmdown._part_path(final)
        part.write_bytes(content[:6])
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin": content}, 200),
        )
        file = ModelFile("a.bin", len(content), hashlib.sha256(content).hexdigest())
        selection = SourceSelection("modelscope", (file,))
        progress = _ProgressStub()
        _download_one("Qwen/demo", file, final, part, selection, None, True, progress, 0, 1)

        assert final.read_bytes() == content
        assert any(update.get("completed") == 0 for _, update in progress.updates)

    def test_fallback_source(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"fallback"
        primary = "https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin"

        def _urlopen(req: Any, timeout: float = 60) -> _FakeResponse:
            if req.full_url == primary:
                raise URLError("primary down")
            return _FakeResponse(content)

        monkeypatch.setattr("urllib.request.urlopen", _urlopen)
        file = ModelFile("a.bin", len(content))
        selection = SourceSelection("modelscope", (file,), fallback="hf-mirror")
        final = tmp_path / "a.bin"
        _download_one(
            "Qwen/demo", file, final, llmdown._part_path(final), selection, None, False, _ProgressStub(), 0, 1
        )
        assert final.read_bytes() == content

    def test_sha256_mismatch_removes_part(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"bad"
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin": content}),
        )
        file = ModelFile("a.bin", len(content), "0" * 64)
        selection = SourceSelection("modelscope", (file,))
        final = tmp_path / "a.bin"
        with pytest.raises(ModelToolError, match="sha256"):
            _download_one(
                "Qwen/demo", file, final, llmdown._part_path(final), selection, None, True, _ProgressStub(), 0, 1
            )
        assert not final.exists()
        assert not llmdown._part_path(final).exists()

    def test_size_mismatch(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin": b"short"}),
        )
        file = ModelFile("a.bin", 100)
        selection = SourceSelection("modelscope", (file,))
        final = tmp_path / "a.bin"
        with pytest.raises(ModelToolError, match="大小不符"):
            _download_one(
                "Qwen/demo", file, final, llmdown._part_path(final), selection, None, False, _ProgressStub(), 0, 1
            )

    def test_all_sources_failed(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        def _raise(req: object, timeout: float = 60) -> Any:
            raise URLError("down")

        monkeypatch.setattr("urllib.request.urlopen", _raise)
        file = ModelFile("a.bin", 1)
        selection = SourceSelection("modelscope", (file,), fallback="hf-mirror")
        final = tmp_path / "a.bin"
        with pytest.raises(ModelToolError, match="下载失败"):
            _download_one(
                "Qwen/demo", file, final, llmdown._part_path(final), selection, None, False, _ProgressStub(), 0, 1
            )

    def test_oversized_part_restarts(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"abc"
        final = tmp_path / "a.bin"
        part = llmdown._part_path(final)
        part.write_bytes(b"too-long")
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin": content}),
        )
        file = ModelFile("a.bin", len(content))
        progress = _ProgressStub()
        _download_one(
            "Qwen/demo", file, final, part, SourceSelection("modelscope", (file,)), None, False, progress, 0, 1
        )

        assert final.read_bytes() == content
        assert any(update.get("completed") == 0 for _, update in progress.updates)

    def test_complete_part_reuses_without_download(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"abc"
        final = tmp_path / "a.bin"
        part = llmdown._part_path(final)
        part.write_bytes(content)

        def _unexpected(*args: Any, **kwargs: Any) -> Any:
            raise AssertionError("不应发起下载")

        monkeypatch.setattr("urllib.request.urlopen", _unexpected)
        file = ModelFile("a.bin", len(content))
        _download_one(
            "Qwen/demo", file, final, part, SourceSelection("modelscope", (file,)), None, False, _ProgressStub(), 0, 1
        )

        assert final.read_bytes() == content

    def test_sha256_file_reports_progress(self, tmp_path: Path) -> None:
        path = tmp_path / "a.bin"
        path.write_bytes(b"x" * 10)
        progress = _ProgressStub()

        digest = llmdown._sha256_file(path, progress, 0)

        assert digest == hashlib.sha256(b"x" * 10).hexdigest()
        assert progress.updates


# ---------------------------------------------------------------------- #
# 多文件下载
# ---------------------------------------------------------------------- #
class TestDownloadFiles:
    def test_all_existing_skips(
        self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        final = tmp_path / "a.bin"
        final.write_bytes(b"1234")
        file = ModelFile("a.bin", 4)

        def _unexpected(*a: Any, **k: Any) -> Any:
            raise AssertionError("不应发起下载")

        monkeypatch.setattr("urllib.request.urlopen", _unexpected)
        download_files("Qwen/demo", [file], tmp_path, SourceSelection("modelscope", (file,)))
        assert "全部文件已存在" in capsys.readouterr().out

    def test_downloads_and_reports(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"abc"
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/sub/a.bin": content}),
        )
        file = ModelFile("sub/a.bin", len(content))
        download_files("Qwen/demo", [file], tmp_path, SourceSelection("modelscope", (file,)), workers=1)
        assert (tmp_path / "sub" / "a.bin").read_bytes() == content

    def test_manifest_records_checksums_and_cleans_stale_part(
        self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
    ) -> None:
        """下载完成后写入大小 / sha256 完成记录，并清掉同名最终文件旁的遗留 .part。"""
        content = b"abc"
        digest = hashlib.sha256(content).hexdigest()
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/sub/a.bin": content}),
        )
        final = tmp_path / "sub" / "a.bin"
        stale = llmdown._part_path(final)
        stale.parent.mkdir(parents=True)
        stale.write_bytes(b"x")
        file = ModelFile("sub/a.bin", len(content), digest)
        download_files("Qwen/demo", [file], tmp_path, SourceSelection("modelscope", (file,)), workers=1)
        manifest = llmdown.read_download_manifest(tmp_path)
        assert manifest is not None
        assert manifest["repo"] == "Qwen/demo"
        assert manifest["files"]["sub/a.bin"] == {"size": len(content), "sha256": digest}
        assert not stale.exists()

    def test_all_existing_writes_manifest(
        self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        """旧目录已下全但缺少完成记录时补写，下次启动不再误判为下载中。"""
        final = tmp_path / "a.bin"
        final.write_bytes(b"1234")
        stale = llmdown._part_path(final)
        stale.write_bytes(b"12")
        monkeypatch.setattr("urllib.request.urlopen", lambda *_a, **_k: pytest.fail("不应发起下载"))
        file = ModelFile("a.bin", 4)
        download_files("Qwen/demo", [file], tmp_path, SourceSelection("modelscope", (file,)))
        assert "全部文件已存在" in capsys.readouterr().out
        assert not stale.exists()
        assert llmdown.manifest_files_complete(tmp_path, llmdown.read_download_manifest(tmp_path))

    def test_oversized_part_restarts(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"abc"
        final = tmp_path / "a.bin"
        llmdown._part_path(final).write_bytes(b"too-long")
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin": content}),
        )
        file = ModelFile("a.bin", len(content))
        download_files("Qwen/demo", [file], tmp_path, SourceSelection("modelscope", (file,)), workers=1)
        assert final.read_bytes() == content

    def test_failures_are_aggregated(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        def _raise(req: object, timeout: float = 60) -> Any:
            raise URLError("down")

        monkeypatch.setattr("urllib.request.urlopen", _raise)
        file = ModelFile("a.bin", 1)
        with pytest.raises(ModelToolError, match="1 个文件下载失败"):
            download_files("Qwen/demo", [file], tmp_path, SourceSelection("modelscope", (file,)), workers=1)


# ---------------------------------------------------------------------- #
# CLI 子命令
# ---------------------------------------------------------------------- #
class TestCli:
    def test_files_via_run_tool(self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]) -> None:
        selection = SourceSelection("modelscope", (ModelFile("a.json", 2, "ABCDEF123456"), ModelFile("b.bin", 3)))
        monkeypatch.setattr(llmdown, "select_source", lambda *a, **k: selection)
        code = run_tool("llmdown", ["files", "Qwen/demo", "--include", "*.json"])
        assert code == 0
        out = capsys.readouterr().out
        assert "a.json" in out
        assert "b.bin" not in out
        assert "合计 2 B" in out

    def test_files_empty_filter(self, monkeypatch: pytest.MonkeyPatch) -> None:
        selection = SourceSelection("modelscope", (ModelFile("a.bin", 2),))
        monkeypatch.setattr(llmdown, "select_source", lambda *a, **k: selection)
        with pytest.raises(ModelToolError, match="过滤后没有文件"):
            llmdown.list_files_cmd("Qwen/demo", include=["*.json"])

    def test_mirror_via_run_tool(self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]) -> None:
        probes = (
            _probe("https://hf-mirror.com/a", throughput=900),
            _probe("https://www.modelscope.cn/a", throughput=10),
        )
        selection = SourceSelection("hf-mirror", (ModelFile("a.bin", 1),), "modelscope", probes)
        monkeypatch.setattr(llmdown, "select_source", lambda *a, **k: selection)
        code = run_tool("llmdown", ["mirror", "Qwen/demo"])
        assert code == 0
        out = capsys.readouterr().out
        assert "hf-mirror" in out
        assert "900 KB/s" in out
        assert "选用源" in out

    def test_mirror_no_common_file(self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]) -> None:
        selection = SourceSelection("modelscope", (ModelFile("a.bin", 1),))
        monkeypatch.setattr(llmdown, "select_source", lambda *a, **k: selection)
        llmdown.mirror_cmd("Qwen/demo")
        assert "无法同文件测速" in capsys.readouterr().out

    def test_download_default_dest_to_models_dir(
        self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str], tmp_path: Path
    ) -> None:
        captured: dict[str, Any] = {}
        selection = SourceSelection("modelscope", (ModelFile("a.bin", 2),))
        models = tmp_path / "models"
        monkeypatch.setenv("FCMD_MODELS", str(models))
        monkeypatch.setenv("FCMD_WORK", str(tmp_path / "ignored-work"))

        def _fake_download(repo: str, files: list[ModelFile], dest: Path, *args: Any) -> None:
            captured.update(repo=repo, files=files, dest=dest)

        monkeypatch.setattr(llmdown, "select_source", lambda *a, **k: selection)
        monkeypatch.setattr(llmdown, "download_files", _fake_download)
        llmdown.download_cmd("Qwen/demo")
        assert captured["dest"] == models / "Qwen/demo"
        assert captured["files"][0].path == "a.bin"
        assert "总大小" in capsys.readouterr().out

    def test_download_empty_filter(self, monkeypatch: pytest.MonkeyPatch) -> None:
        selection = SourceSelection("modelscope", (ModelFile("a.bin", 2),))
        monkeypatch.setattr(llmdown, "select_source", lambda *a, **k: selection)
        with pytest.raises(ModelToolError, match="过滤后没有文件"):
            llmdown.download_cmd("Qwen/demo", include=["*.json"])

    def test_download_quant_via_run_tool(
        self, monkeypatch: pytest.MonkeyPatch, tmp_path: Path, capsys: pytest.CaptureFixture[str]
    ) -> None:
        captured: dict[str, Any] = {}
        selection = SourceSelection(
            "modelscope",
            (ModelFile("model-UD-Q4_K_XL.gguf", 2), ModelFile("model-Q5_K_M.gguf", 3)),
        )

        def _fake_download(repo: str, files: list[ModelFile], dest: Path, *args: Any) -> None:
            captured.update(repo=repo, files=files, dest=dest)

        monkeypatch.setenv("FCMD_MODELS", str(tmp_path / "models"))
        monkeypatch.setattr(llmdown, "select_source", lambda *a, **k: selection)
        monkeypatch.setattr(llmdown, "download_files", _fake_download)
        code = run_tool("llmdown", ["download", "Qwen/demo", "--quant", "UD-Q4_K_XL"])
        assert code == 0
        assert [file.path for file in captured["files"]] == ["model-UD-Q4_K_XL.gguf"]
        assert "总大小" in capsys.readouterr().out

    def test_search_via_run_tool(self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]) -> None:
        result = ModelSearch(
            (
                ModelSummary(
                    repo="Qwen/demo",
                    name="demo",
                    owner="Qwen",
                    tasks=("文本生成",),
                    downloads=1234,
                    stars=5,
                    updated=1700000000,
                    storage_size=2048,
                ),
            ),
            1,
        )
        monkeypatch.setattr(llmdown, "search_models", lambda *a, **k: result)
        code = run_tool("llmdown", ["search", "--keyword", "qwen"])
        assert code == 0
        out = capsys.readouterr().out
        assert "Qwen/demo" in out
        assert "文本生成" in out
        assert "1,234" in out

    def test_search_empty_result(self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]) -> None:
        monkeypatch.setattr(llmdown, "search_models", lambda *a, **k: ModelSearch((), 0))
        llmdown.search_cmd("nothing")
        assert "没有匹配的模型" in capsys.readouterr().out

    def test_info_via_run_tool(self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]) -> None:
        info = ModelInfo(
            summary=ModelSummary(repo="Qwen/demo", name="demo", owner="Qwen", chinese_name="演示", downloads=7),
            description="desc",
            readme="# README\n内容",
            organization="Qwen",
            frameworks=("PyTorch",),
            architectures=("Transformer",),
            languages=("zh",),
            revision="master",
        )
        monkeypatch.setattr(llmdown, "fetch_model_info", lambda *a, **k: info)
        code = run_tool("llmdown", ["info", "Qwen/demo", "--readme", "--limit", "5"])
        assert code == 0
        out = capsys.readouterr().out
        assert "演示" in out
        assert "PyTorch" in out
        assert "已截断" in out

    def test_local_lists_models(self, tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
        model = tmp_path / "Qwen" / "demo"
        model.mkdir(parents=True)
        (model / "a.bin").write_bytes(b"1234")
        (model / "b.bin.part").write_bytes(b"1")
        llmdown.local_cmd(tmp_path)
        out = capsys.readouterr().out
        assert "Qwen/demo" in out
        assert "未完成" in out

    def test_local_empty(self, tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
        llmdown.local_cmd(tmp_path / "missing")
        assert "没有已下载的模型" in capsys.readouterr().out


# ---------------------------------------------------------------------- #
# ModelScope 搜索 / 详情
# ---------------------------------------------------------------------- #
class TestSearchModels:
    def _payload(self) -> dict[str, Any]:
        return {
            "Code": 200,
            "Data": {
                "Model": {
                    "TotalCount": 42,
                    "Models": [
                        {
                            "Name": "Qwen3-Coder",
                            "Path": "Qwen",
                            "ChineseName": "千问代码",
                            "Downloads": 123,
                            "Stars": 4,
                            "Tasks": [{"Name": "text-generation", "ChineseName": "文本生成"}, "bad-task"],
                            "Tags": ["llm", None, ""],
                            "License": "Apache-2.0",
                            "LastUpdatedTime": 1700000000,
                            "StorageSize": 4096,
                        },
                        {"Name": ""},
                    ],
                }
            },
        }

    def test_search_request_and_parse(self, monkeypatch: pytest.MonkeyPatch) -> None:
        captured: dict[str, Any] = {}

        def _urlopen(req: Any, timeout: float = 30) -> _FakeResponse:
            import json

            captured["method"] = req.get_method()
            captured["body"] = json.loads(req.data)
            return _FakeResponse(json.dumps(self._payload()).encode())

        monkeypatch.setattr("urllib.request.urlopen", _urlopen)
        result = search_models(" qwen ", page=2, page_size=10, sort="modified")

        assert captured["method"] == "PUT"
        assert captured["body"] == {
            "PageSize": 10,
            "PageNumber": 2,
            "SortBy": "GmtModified",
            "Target": "",
            "SingleCriterion": [],
            "Name": "qwen",
        }
        assert result.total == 42
        assert result.page == 2
        assert result.page_size == 10
        assert len(result.items) == 1
        item = result.items[0]
        assert item.repo == "Qwen/Qwen3-Coder"
        assert item.chinese_name == "千问代码"
        assert item.tasks == ("文本生成",)
        assert item.tags == ("llm",)
        assert item.downloads == 123
        assert item.storage_size == 4096

    def test_search_models_multi_merges_and_dedupes(self, monkeypatch: pytest.MonkeyPatch) -> None:
        """多关键字并行搜索：按关键字顺序去重合并，第一页各家族都有代表。"""
        from fcmd.apps.llm import llmdown as module

        calls: list[str] = []

        def fake(keyword: str, page: int = 1, page_size: int = 20, sort: str = "default", timeout: float = 30):
            calls.append(keyword)
            return ModelSearch(
                items=(
                    ModelSummary(repo=f"{keyword}/official", storage_size=1024**3),
                    ModelSummary(repo="shared/duplicate", storage_size=1024**3),
                ),
                total=2,
                page=page,
                page_size=page_size,
            )

        monkeypatch.setattr(module, "search_models", fake)
        result = module.search_models_multi(("Qwen-Image", "FLUX"), page=1, page_size=10)
        assert sorted(calls) == ["FLUX", "Qwen-Image"]
        assert [item.repo for item in result.items] == [
            "Qwen-Image/official",
            "shared/duplicate",
            "FLUX/official",
        ]
        assert result.total == 4
        assert result.page == 1

    def test_invalid_pagination(self) -> None:
        with pytest.raises(ModelToolError, match="分页参数非法"):
            search_models(page=0)
        with pytest.raises(ModelToolError, match="分页参数非法"):
            search_models(page_size=0)
        with pytest.raises(ModelToolError, match="分页参数非法"):
            search_models(page_size=101)

    def test_format_error(self, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen({"Message": "boom"}))
        with pytest.raises(ModelToolError, match="模型列表格式异常: boom"):
            search_models("qwen")

    def test_empty_result(self, monkeypatch: pytest.MonkeyPatch) -> None:
        payload = {"Data": {"Model": {"TotalCount": 0, "Models": [{"Name": ""}]}}}
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen(payload))
        result = search_models()
        assert result.items == ()
        assert result.total == 0

    @pytest.mark.parametrize(
        ("sort", "expected"),
        [
            ("default", "Default"),
            ("modified", "GmtModified"),
            ("created", "GmtCreated"),
            ("downloads", "DownloadsCount"),
            ("stars", "StarsCount"),
        ],
    )
    def test_sort_mapping(self, monkeypatch: pytest.MonkeyPatch, sort: str, expected: str) -> None:
        captured: dict[str, Any] = {}

        def _urlopen(req: Any, timeout: float = 30) -> _FakeResponse:
            import json

            captured["body"] = json.loads(req.data)
            return _FakeResponse(json.dumps({"Data": {"Model": {"TotalCount": 0, "Models": []}}}).encode())

        monkeypatch.setattr("urllib.request.urlopen", _urlopen)
        search_models(sort=sort)  # type: ignore[arg-type]
        assert captured["body"]["SortBy"] == expected

    def test_summary_owner_fallbacks(self) -> None:
        assert _summary_from_item({"Name": "m", "Path": "Qwen"}).owner == "Qwen"
        assert _summary_from_item({"Name": "m", "Author": "deepseek-ai"}).owner == "deepseek-ai"
        assert _summary_from_item({"Name": "m", "Publisher": "BAAI"}).owner == "BAAI"
        assert _summary_from_item({"Name": "m"}).owner == ""


class TestSeries:
    """模型系列识别 / 筛选 / 知名度排序（识别不出归入「其他」）。"""

    @staticmethod
    def _items() -> tuple[ModelSummary, ...]:
        return (
            ModelSummary(repo="random/foo-model"),
            ModelSummary(repo="THUDM/chatglm3-6b"),
            ModelSummary(repo="microsoft/phi-2"),
            ModelSummary(repo="google/gemma-7b"),
            ModelSummary(repo="deepseek-ai/DeepSeek-V3"),
            ModelSummary(repo="qwen/Qwen2.5-7B"),
            ModelSummary(repo="Qwen/Qwen3-8B"),
            ModelSummary(repo="meta-llama/Llama-3.1-8B"),
            ModelSummary(repo="mistralai/Mistral-7B"),
            ModelSummary(repo="01-ai/Yi-6B"),
        )

    def test_series_recognition(self) -> None:
        expected = {
            "meta-llama/Llama-3.1-8B": "Llama",
            "Qwen/Qwen3-8B": "Qwen",
            "qwen/Qwen2.5-7B": "Qwen",
            "deepseek-ai/DeepSeek-V3": "DeepSeek",
            "google/gemma-7b": "Gemma",
            "mistralai/Mistral-7B": "Mistral",
            "microsoft/phi-2": "Phi",
            "01-ai/Yi-6B": "Yi",
            "THUDM/chatglm3-6b": "GLM",
            "random/foo-model": "其他",
        }
        assert {item.repo: model_series(item) for item in self._items()} == expected

    def test_series_ranking_is_single_source(self) -> None:
        labels = [label for label, _patterns in MODEL_SERIES_RANKING]
        assert labels[0] == "Llama"
        assert labels[:5] == ["Llama", "GPT", "Stable Diffusion", "Qwen", "DeepSeek"]
        assert len(labels) == len(set(labels))
        assert series_rank("Qwen") < series_rank("GLM")
        assert series_rank("其他") == len(MODEL_SERIES_RANKING)
        assert series_rank("不存在的系列") == len(MODEL_SERIES_RANKING)

    def test_series_options_follow_ranking_with_other_last(self) -> None:
        assert series_options(self._items()) == (
            "Llama",
            "Qwen",
            "DeepSeek",
            "Mistral",
            "Gemma",
            "Phi",
            "Yi",
            "GLM",
            "其他",
        )

    def test_filter_by_series(self) -> None:
        items = self._items()
        assert [item.repo for item in filter_by_series(items, "Qwen")] == ["qwen/Qwen2.5-7B", "Qwen/Qwen3-8B"]
        assert [item.repo for item in filter_by_series(items, "qwen")] == ["qwen/Qwen2.5-7B", "Qwen/Qwen3-8B"]
        assert [item.repo for item in filter_by_series(items, "其他")] == ["random/foo-model"]
        assert filter_by_series(items, "") == items

    def test_series_matches_substring(self) -> None:
        assert series_matches("Stable Diffusion", "diff")
        assert series_matches("Qwen", "QWE")
        assert not series_matches("Qwen", "llama")
        assert series_matches("Qwen", "")

    def test_sort_by_popularity_is_stable(self) -> None:
        ordered = sort_by_popularity(self._items())
        assert [model_series(item) for item in ordered] == [
            "Llama",
            "Qwen",
            "Qwen",
            "DeepSeek",
            "Mistral",
            "Gemma",
            "Phi",
            "Yi",
            "GLM",
            "其他",
        ]
        # 同系列保持服务端返回顺序（qwen/Qwen2.5 在 Qwen/Qwen3 之前）
        assert [item.repo for item in ordered if model_series(item) == "Qwen"] == [
            "qwen/Qwen2.5-7B",
            "Qwen/Qwen3-8B",
        ]

    def test_search_cmd_filters_current_page(
        self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        result = ModelSearch(
            (
                ModelSummary(repo="Qwen/demo", downloads=1),
                ModelSummary(repo="BAAI/embed", downloads=2),
            ),
            2,
        )
        monkeypatch.setattr(llmdown, "search_models", lambda *a, **k: result)

        llmdown.search_cmd("", series="Qwen")

        out = capsys.readouterr().out
        assert "Qwen/demo" in out
        assert "BAAI/embed" not in out

    def test_search_cmd_series_no_match(
        self, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        monkeypatch.setattr(llmdown, "search_models", lambda *a, **k: ModelSearch((ModelSummary(repo="BAAI/x"),), 1))
        llmdown.search_cmd("", series="Qwen")
        assert "没有匹配的模型" in capsys.readouterr().out


class TestFetchTasks:
    def _payload(self) -> dict[str, Any]:
        return {
            "Data": {
                "Domains": [
                    {
                        "DomainName": "nlp",
                        "DomainChineseName": "自然语言处理",
                        "Tasks": [
                            {"Name": "text-generation", "ChineseName": "文本生成"},
                            {"Name": "text-generation", "ChineseName": "重复任务"},
                            {"Name": "", "ChineseName": "空任务"},
                        ],
                    },
                    {"DomainName": "audio", "Tasks": [{"Name": "auto-speech-recognition", "ChineseName": "语音识别"}]},
                    "bad-domain",
                ]
            }
        }

    def test_parse_tasks(self, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen(self._payload()))
        tasks = fetch_tasks()

        assert [task.name for task in tasks] == ["text-generation", "auto-speech-recognition"]
        assert [task.label for task in tasks] == ["文本生成", "语音识别"]
        assert tasks[0].domain == "自然语言处理"
        assert tasks[1].domain == "audio"

    def test_label_fallback(self) -> None:
        assert ModelTask("text-generation").label == "text-generation"

    def test_format_error(self, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen({"Message": "boom"}))
        with pytest.raises(ModelToolError, match="任务列表格式异常: boom"):
            fetch_tasks()


class TestFetchModelInfo:
    def test_parse_detail(self, monkeypatch: pytest.MonkeyPatch) -> None:
        payload = {
            "Data": {
                "Name": "Qwen3-Coder",
                "Path": "Qwen",
                "ChineseName": "千问代码",
                "Description": "描述",
                "ReadMeContent": "# README",
                "Downloads": 9,
                "Stars": 3,
                "Tasks": [{"Name": "text-generation", "ChineseName": "文本生成"}],
                "Tags": ["llm"],
                "License": "Apache-2.0",
                "LastUpdatedTime": 1700000000,
                "StorageSize": 8192,
                "Organization": {"FullName": "通义千问"},
                "Frameworks": ["PyTorch"],
                "Architectures": ["Transformer"],
                "ModelType": ["text-generation"],
                "Language": ["zh", "en"],
                "Revision": "master",
                "CreatedTime": 1600000000,
                "SupportInference": "True",
            }
        }
        captured: dict[str, str] = {}

        def _urlopen(req: Any, timeout: float = 30) -> _FakeResponse:
            import json

            captured["url"] = req.full_url
            return _FakeResponse(json.dumps(payload).encode())

        monkeypatch.setattr("urllib.request.urlopen", _urlopen)
        info = fetch_model_info(" Qwen/Qwen3-Coder ")

        assert captured["url"] == "https://www.modelscope.cn/api/v1/models/Qwen/Qwen3-Coder"
        assert info.summary.repo == "Qwen/Qwen3-Coder"
        assert info.organization == "通义千问"
        assert info.readme == "# README"
        assert info.frameworks == ("PyTorch",)
        assert info.architectures == ("Transformer",)
        assert info.model_types == ("text-generation",)
        assert info.languages == ("zh", "en")
        assert info.revision == "master"
        assert info.created == 1600000000
        assert info.inference == "True"

    def test_invalid_repo(self) -> None:
        with pytest.raises(ModelToolError, match="<组织>/<模型>"):
            fetch_model_info("demo")

    def test_format_error(self, monkeypatch: pytest.MonkeyPatch) -> None:
        monkeypatch.setattr("urllib.request.urlopen", _json_urlopen({"Message": "not found"}))
        with pytest.raises(ModelToolError, match="模型详情格式异常: not found"):
            fetch_model_info("Qwen/demo")


class TestFormatTimestamp:
    def test_values(self) -> None:
        assert format_timestamp(0) == "-"
        assert format_timestamp(-1) == "-"
        assert format_timestamp(1700000000) == datetime.fromtimestamp(1700000000).strftime("%Y-%m-%d")
        assert format_timestamp(10**20) == "-"


# ---------------------------------------------------------------------- #
# 本地模型管理
# ---------------------------------------------------------------------- #
class TestLocalModels:
    def test_scan_models(self, tmp_path: Path) -> None:
        model = tmp_path / "Qwen" / "demo"
        (model / "sub").mkdir(parents=True)
        (model / "a.bin").write_bytes(b"1234")
        (model / "sub" / "b.bin").write_bytes(b"12")
        (model / "c.bin.part").write_bytes(b"1")
        (tmp_path / "empty" / "no-files").mkdir(parents=True)

        models = scan_local_models(tmp_path)

        assert len(models) == 1
        item = models[0]
        assert item.repo == "Qwen/demo"
        assert item.path == model
        assert item.size == 7
        assert item.files == 3
        assert item.partial == 1
        assert item.weights == 2  # a.bin / b.bin；.part 不计入可用权重
        assert item.complete is False

    def test_scan_ignores_stale_part_with_final_file(self, tmp_path: Path) -> None:
        """最终文件旁的遗留 .part 不算未完成，启动时直接显示已完成。"""
        model = tmp_path / "Qwen" / "demo"
        model.mkdir(parents=True)
        (model / "a.gguf").write_bytes(b"1234")
        (model / "a.gguf.part").write_bytes(b"1")

        item = scan_local_models(tmp_path)[0]

        assert item.files == 1
        assert item.partial == 0
        assert item.complete is True

    def test_scan_manifest_overrides_leftover_part(self, tmp_path: Path) -> None:
        """完成记录覆盖的文件都在且大小一致时，其它残留 .part 不再阻挡已完成状态。"""
        model = tmp_path / "Qwen" / "demo"
        model.mkdir(parents=True)
        (model / "a.gguf").write_bytes(b"1234")
        (model / "b.gguf.part").write_bytes(b"1")
        file = ModelFile("a.gguf", 4)
        llmdown.write_download_manifest(model, "Qwen/demo", "modelscope", None, [file])

        item = scan_local_models(tmp_path)[0]

        assert item.partial == 0
        assert item.complete is True

    def test_scan_single_level_layout(self, tmp_path: Path) -> None:
        """手工整理的一级模型目录（文件直接放在目录下）也要能被列出。"""
        model = tmp_path / "Qwen3.5-4B"
        model.mkdir()
        (model / "Qwen3.5-4B-Q4_K_M.gguf").write_bytes(b"1234")
        (model / "README.md").write_bytes(b"1")
        (tmp_path / "image" / "loras").mkdir(parents=True)

        models = scan_local_models(tmp_path)

        assert [item.repo for item in models] == ["Qwen3.5-4B"]
        assert models[0].path == model
        assert models[0].files == 2

    def test_scan_missing_root(self, tmp_path: Path) -> None:
        assert scan_local_models(tmp_path / "missing") == []

    def test_scan_permission_error_is_raised(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        """目录读取失败要抛出 OSError，由界面显式提示，而不是伪装成空列表。"""
        (tmp_path / "Qwen" / "demo").mkdir(parents=True)

        def _denied(_self: Path):
            raise PermissionError(13, "拒绝访问")

        monkeypatch.setattr(Path, "iterdir", _denied)
        with pytest.raises(PermissionError):
            scan_local_models(tmp_path)

    def test_delete_single_level_model(self, tmp_path: Path) -> None:
        model = tmp_path / "Qwen3.5-4B"
        model.mkdir()
        (model / "a.gguf").write_bytes(b"1")

        removed = delete_local_model(tmp_path, "Qwen3.5-4B")

        assert removed == model.resolve()
        assert not model.exists()

    def test_delete_model(self, tmp_path: Path) -> None:
        model = tmp_path / "Qwen" / "demo"
        model.mkdir(parents=True)
        (model / "a.bin").write_bytes(b"1")

        removed = delete_local_model(tmp_path, "Qwen/demo")

        assert removed == model.resolve()
        assert not model.exists()

    def test_delete_rejects_outside_root(self, tmp_path: Path) -> None:
        outside = tmp_path.parent / "outside-model"
        outside.mkdir(exist_ok=True)
        with pytest.raises(ModelToolError, match="拒绝删除"):
            delete_local_model(tmp_path / "models", "../outside-model")
        assert outside.exists()

    def test_delete_missing(self, tmp_path: Path) -> None:
        with pytest.raises(ModelToolError, match="目录不存在"):
            delete_local_model(tmp_path, "Qwen/missing")


# ---------------------------------------------------------------------- #
# 进度回调与取消
# ---------------------------------------------------------------------- #
class TestReporterProgress:
    def test_events_and_clamp(self) -> None:
        events: list[ProgressEvent] = []
        progress = _ReporterProgress(events.append)
        task = progress.add_task("a.bin", total=10)
        progress.update(task, advance=4)
        progress.update(task, advance=100)
        progress.remove_task(task)

        assert [(event.task, event.state, event.completed) for event in events] == [
            ("a.bin", "start", 0),
            ("a.bin", "update", 4),
            ("a.bin", "update", 10),
            ("a.bin", "done", 10),
        ]

    def test_context_exit_finishes_remaining_tasks(self) -> None:
        events: list[ProgressEvent] = []
        with _ReporterProgress(events.append) as progress:
            progress.add_task("总进度", total=3)
        assert events[-1].state == "done"
        assert events[-1].total == 3


class TestCancellation:
    def test_sha256_stops(self, tmp_path: Path) -> None:
        path = tmp_path / "a.bin"
        path.write_bytes(b"x" * 10)
        with pytest.raises(DownloadCancelled):
            llmdown._sha256_file(path, should_stop=lambda: True)

    def test_download_files_cancel_keeps_part(self, tmp_path: Path) -> None:
        part = llmdown._part_path(tmp_path / "a.bin")
        part.write_bytes(b"abc")
        file = ModelFile("a.bin", 10)
        with pytest.raises(DownloadCancelled, match=r"保留 \.part"):
            download_files(
                "Qwen/demo",
                [file],
                tmp_path,
                SourceSelection("modelscope", (file,)),
                workers=1,
                should_stop=lambda: True,
            )
        assert part.read_bytes() == b"abc"

    def test_reporter_receives_progress(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
        content = b"abc"
        monkeypatch.setattr(
            "urllib.request.urlopen",
            _download_urlopen({"https://www.modelscope.cn/models/Qwen/demo/resolve/master/a.bin": content}),
        )
        events: list[ProgressEvent] = []
        file = ModelFile("a.bin", len(content))
        download_files(
            "Qwen/demo",
            [file],
            tmp_path,
            SourceSelection("modelscope", (file,)),
            workers=1,
            reporter=events.append,
        )

        assert ("总进度", "start") in {(event.task, event.state) for event in events}
        assert ("a.bin", "done") in {(event.task, event.state) for event in events}
        assert any(event.task == "总进度" and event.completed == len(content) for event in events)


def test_quant_options_skip_auxiliary_gguf() -> None:
    """MTP 草稿头 / imatrix / mmproj 不参与量化聚合（unsloth 目录布局）。"""
    files = [
        ModelFile("UD-Q4_K_XL/model-UD-Q4_K_XL-00001-of-00002.gguf", 100),
        ModelFile("UD-Q4_K_XL/model-UD-Q4_K_XL-00002-of-00002.gguf", 100),
        ModelFile("MTP/mtp-model-Q4_K.gguf", 5),
        ModelFile("imatrix_unsloth.gguf", 3),
        ModelFile("mmproj-F16.gguf", 4),
    ]
    options = quant_options(files)
    assert [option.label for option in options] == ["UD-Q4_K_XL"]
    assert options[0].shards == 2


def test_is_auxiliary_gguf() -> None:
    """辅助 GGUF 判定：MTP 目录 / 前缀、imatrix、mmproj、projector。"""
    from fcmd.apps.llm._llmquant import is_auxiliary_gguf

    assert is_auxiliary_gguf("MTP/mtp-model-Q4_K.gguf")
    assert is_auxiliary_gguf("mtp-model-Q4_K.gguf")
    assert is_auxiliary_gguf("imatrix_unsloth.gguf")
    assert is_auxiliary_gguf("mmproj-F16.gguf")
    assert is_auxiliary_gguf("model/model.projector.gguf") is False
    assert is_auxiliary_gguf("projector-model.gguf")
    assert not is_auxiliary_gguf("UD-Q4_K_XL/model-UD-Q4_K_XL-00001-of-00002.gguf")
    assert not is_auxiliary_gguf("README.md")


def test_quant_options_pick_single_mmproj() -> None:
    """仓库带多份 mmproj（BF16 / F16 / F32）时只挑一份，避免每次下载多拉 1–3 GB。"""
    files = [
        ModelFile("UD-Q4_K_XL/model-UD-Q4_K_XL-00001-of-00002.gguf", 100),
        ModelFile("UD-Q4_K_XL/model-UD-Q4_K_XL-00002-of-00002.gguf", 100),
        ModelFile("mmproj-BF16.gguf", 5),
        ModelFile("mmproj-F16.gguf", 5),
        ModelFile("mmproj-F32.gguf", 10),
    ]
    (option,) = quant_options(files)
    mmproj = [file.path for file in option.files if "mmproj" in file.path]
    assert mmproj == ["mmproj-F16.gguf"]


class TestSiblingGgufRepo:
    """纯权重仓库的量化版在独立 ``-GGUF`` 仓库：下载前用它给出可执行提示。"""

    def test_finds_sibling_with_quantized_gguf(self, monkeypatch: pytest.MonkeyPatch) -> None:
        from fcmd.apps.llm import llmdown

        seen: list[str] = []

        def fake_fetch(repo: str, source: str, revision: str | None = None, timeout: float = 1.0) -> list[ModelFile]:
            seen.append(repo)
            if repo == "org/model-GGUF":
                return [ModelFile("model-UD-Q4_K_XL.gguf", 10)]
            raise llmdown.ModelToolError("仓库不存在")

        monkeypatch.setattr(llmdown, "fetch_files", fake_fetch)
        assert llmdown.sibling_gguf_repo("org/model") == "org/model-GGUF"
        assert seen[0] == "org/model-GGUF"

    def test_returns_none_without_quantized_files(self, monkeypatch: pytest.MonkeyPatch) -> None:
        from fcmd.apps.llm import llmdown

        files = [ModelFile("config.json", 1), ModelFile("model.safetensors", 2)]
        monkeypatch.setattr(llmdown, "fetch_files", lambda *args, **kwargs: files)
        assert llmdown.sibling_gguf_repo("org/model") is None

    def test_skips_gguf_repo_and_invalid_ident(self) -> None:
        from fcmd.apps.llm import llmdown

        assert llmdown.sibling_gguf_repo("org/model-GGUF") is None
        assert llmdown.sibling_gguf_repo("model") is None
