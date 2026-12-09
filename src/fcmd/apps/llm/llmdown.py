"""llmdown - 大模型仓库下载工具。

面向 Qwen 等大模型权重仓库，支持两个国内可用源：

* ``modelscope`` —— 魔搭（www.modelscope.cn），国内直连，默认优先；
* ``hf-mirror`` —— HuggingFace 国内镜像（hf-mirror.com），作为兜底源。

``auto`` 模式会同时拉取两源清单，对同名大文件做两阶段实测下载吞吐
（复用 :func:`fcmd.infras.net.probe_mirrors`），按吞吐与延迟选优。
下载过程用 rich 展示单文件 / 总进度、实时速度与剩余时间，支持 HTTP Range
断点续传、已存在文件跳过与 sha256 校验。

示例
----
    fcmd llmdown files Qwen/Qwen3-Coder-30B-A3B-Instruct
    fcmd llmdown mirror Qwen/Qwen3-Coder-30B-A3B-Instruct
    fcmd llmdown download Qwen/Qwen3-Coder-30B-A3B-Instruct --dest D:/models
    fcmd llmdown download Qwen/Qwen3-Coder-30B-A3B-Instruct --include "*.safetensors"
"""

from __future__ import annotations

import fnmatch
import hashlib
import json
import re
import shutil
import threading
from collections.abc import Callable, Sequence
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path
from typing import TYPE_CHECKING, Any, Literal
from urllib.error import HTTPError, URLError
from urllib.parse import quote

import fcmd
from fcmd.apps.llm import _llmconfig
from fcmd.apps.llm._llmquant import QuantTag, is_auxiliary_gguf, parse_quant_tag
from fcmd.apps.llm.llmbase import human_size
from fcmd.console import Table, get_console

if TYPE_CHECKING:
    from fcmd.infras.net import UrlProbe

__all__ = [
    "MODEL_SERIES_RANKING",
    "DownloadCancelled",
    "LocalModel",
    "ModelFile",
    "ModelInfo",
    "ModelSearch",
    "ModelSummary",
    "ModelTask",
    "ProgressEvent",
    "QuantOption",
    "SourceSelection",
    "delete_local_model",
    "describe_selection",
    "download_files",
    "fetch_files",
    "fetch_model_info",
    "fetch_tasks",
    "filter_by_series",
    "filter_files",
    "find_quant_option",
    "format_timestamp",
    "model_series",
    "quant_options",
    "scan_local_models",
    "search_models",
    "select_source",
    "series_matches",
    "series_options",
    "series_rank",
    "sibling_gguf_repo",
    "sort_by_popularity",
]

SourceName = Literal["auto", "modelscope", "hf-mirror"]

_UA = "fcmd-llmdown/0.3.10"
_SOURCES: tuple[str, str] = ("modelscope", "hf-mirror")
_DEFAULT_REVISION = {"modelscope": "master", "hf-mirror": "main"}
_API_URL = {
    "modelscope": "https://www.modelscope.cn/api/v1/models/{repo}/repo/files?Revision={revision}&Recursive=true",
    "hf-mirror": "https://hf-mirror.com/api/models/{repo}/tree/{revision}?recursive=true",
}
_FILE_URL = {
    "modelscope": "https://www.modelscope.cn/models/{repo}/resolve/{revision}/{path}",
    "hf-mirror": "https://hf-mirror.com/{repo}/resolve/{revision}/{path}",
}
_MODEL_INFO_URL = "https://www.modelscope.cn/api/v1/models/{repo}"
_MODEL_SEARCH_URL = "https://www.modelscope.cn/api/v1/dolphin/models"
_MODEL_TASKS_URL = "https://www.modelscope.cn/api/v1/tasks"
_MODEL_SORTS = {
    "default": "Default",
    "modified": "GmtModified",
    "created": "GmtCreated",
    "downloads": "DownloadsCount",
    "stars": "StarsCount",
}
_MANIFEST_TIMEOUT = 30.0
_PROBE_TIMEOUT = 5.0
_STREAM_TIMEOUT = 60.0
_CHUNK_SIZE = 1024 * 1024
_SOURCE_BY_HOST = {"www.modelscope.cn": "modelscope", "hf-mirror.com": "hf-mirror"}
_OTHER_SERIES = "其他"
# 模型系列知名度排名（单一数据源：顺序即界面默认展示顺序，越靠前越知名）。
# 依据：按 2024–2026 年 Hugging Face 下载 / 点赞、Open LLM Leaderboard、LMArena
# 等国际开源社区与主流榜单的普遍认知做粗排，不追求精确名次；新增或调整系列
# 只改这张表，筛选选项、默认排序与「其他」置末都会自动跟随。
# 每项为 ``(系列显示名, 识别关键词)``，关键词以小写、无分隔符形式给出。
MODEL_SERIES_RANKING: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("Llama", ("llama", "codellama", "tinyllama")),
    ("GPT", ("gpt", "chatgpt")),
    ("Stable Diffusion", ("stablediffusion", "sdxl")),
    ("Qwen", ("qwen",)),
    ("DeepSeek", ("deepseek",)),
    ("Mistral", ("mistral",)),
    ("BERT", ("bert", "roberta")),
    ("Whisper", ("whisper",)),
    ("Gemma", ("gemma",)),
    ("Phi", ("phi",)),
    ("T5", ("t5", "mt5")),
    ("Claude", ("claude",)),
    ("Mixtral", ("mixtral",)),
    ("Falcon", ("falcon",)),
    ("Yi", ("yi",)),
    ("GLM", ("chatglm", "glm")),
    ("Kimi", ("kimi", "moonshot")),
    ("Baichuan", ("baichuan",)),
    ("InternLM", ("internlm",)),
    ("MiniMax", ("minimax",)),
    ("Command R", ("command",)),
    ("Grok", ("grok",)),
    ("Nemotron", ("nemotron",)),
    ("Vicuna", ("vicuna",)),
    ("Alpaca", ("alpaca",)),
    ("WizardLM", ("wizardlm",)),
    ("OLMo", ("olmo",)),
    ("DBRX", ("dbrx",)),
    ("BLOOM", ("bloom",)),
    ("SmolLM", ("smollm",)),
    ("Granite", ("granite",)),
)


class ModelToolError(RuntimeError):
    """模型仓库清单 / 下载失败。"""


class DownloadCancelled(ModelToolError):
    """用户取消下载；已下载部分保留为 ``.part`` 供下次续传。"""


class _ReporterProgress:
    """把 rich Progress 的最小接口转成 :class:`ProgressEvent` 回调。

    GUI 等前端无需依赖 rich，即可拿到整体 / 单文件进度。
    """

    def __init__(self, reporter: Callable[[ProgressEvent], None]) -> None:
        self._reporter = reporter
        self._tasks: dict[int, tuple[str, int, int]] = {}
        self._lock = threading.Lock()
        self._next_id = 0

    def __enter__(self) -> _ReporterProgress:
        return self

    def __exit__(self, *_exc: object) -> None:
        with self._lock:
            tasks = list(self._tasks.items())
            self._tasks.clear()
        for _, (description, completed, total) in tasks:
            self._reporter(ProgressEvent(description, "done", completed, total))

    def _emit(
        self,
        description: str,
        state: Literal["start", "update", "done"],
        completed: int,
        total: int,
    ) -> None:
        self._reporter(ProgressEvent(description, state, completed, total))

    def add_task(self, description: str, total: int | None = None, completed: int = 0) -> int:
        with self._lock:
            task_id = self._next_id
            self._next_id += 1
            self._tasks[task_id] = (description, completed, total or 0)
        self._emit(description, "start", completed, total or 0)
        return task_id

    def update(self, task: int, advance: int = 0, completed: int | None = None, **_kwargs: Any) -> None:
        with self._lock:
            description, current, total = self._tasks.get(task, ("", 0, 0))
            value = completed if completed is not None else current + advance
            if total:
                value = max(0, min(value, total))
            self._tasks[task] = (description, value, total)
        self._emit(description, "update", value, total)

    def remove_task(self, task: int) -> None:
        with self._lock:
            description, completed, total = self._tasks.pop(task, ("", 0, 0))
        self._emit(description, "done", completed, total)


@dataclass(frozen=True, slots=True)
class ModelFile:
    """仓库内的单个文件。

    Attributes
    ----------
    path:
        仓库内相对路径（如 ``model-00001-of-00016.safetensors``）。
    size:
        文件字节数；清单未提供时为 ``0``。
    sha256:
        文件 sha256；镜像只提供 sha1 时为空串（不参与校验）。
    """

    path: str
    size: int
    sha256: str = ""


@dataclass(frozen=True, slots=True)
class QuantOption:
    """仓库内的一个已量化 GGUF 选项（可能含多个分片与 mmproj）。"""

    label: str
    family: str
    dynamic: bool
    files: tuple[ModelFile, ...]
    total_size: int

    @property
    def shards(self) -> int:
        """GGUF 分片数（不含 mmproj）。"""
        return sum(1 for file in self.files if "mmproj" not in file.path.lower())

    @property
    def display(self) -> str:
        """列表项文本：``UD-Q4_K_XL · 18.6 GB · 3 分片 · 动态``。"""
        size = human_size(self.total_size)
        parts = [self.label, size]
        if self.shards > 1:
            parts.append(f"{self.shards} 分片")
        if self.dynamic:
            parts.append("动态")
        return " · ".join(parts)


@dataclass(frozen=True, slots=True)
class SourceSelection:
    """源选择结果。

    Attributes
    ----------
    source:
        主源名称（``modelscope`` / ``hf-mirror``）。
    files:
        主源的文件清单。
    fallback:
        单文件下载失败时可回退的源；无可用兜底源时为 ``None``。
    probes:
        ``auto`` 模式下的测速排名（按实测吞吐与延迟降序）；显式指定源时为空。
    """

    source: str
    files: tuple[ModelFile, ...]
    fallback: str | None = None
    probes: tuple[UrlProbe, ...] = ()


@dataclass(frozen=True, slots=True)
class ModelSummary:
    """ModelScope 模型列表中的一条摘要。"""

    repo: str
    name: str = ""
    owner: str = ""
    chinese_name: str = ""
    downloads: int = 0
    stars: int = 0
    tasks: tuple[str, ...] = ()
    tags: tuple[str, ...] = ()
    license: str = ""
    updated: int = 0
    storage_size: int = 0


@dataclass(frozen=True, slots=True)
class ModelTask:
    """ModelScope 的一个任务类别（用于界面类别筛选）。"""

    name: str
    chinese_name: str = ""
    domain: str = ""

    @property
    def label(self) -> str:
        """界面显示名：优先中文名，缺失时回落英文名。"""
        return self.chinese_name or self.name


@dataclass(frozen=True, slots=True)
class ModelSearch:
    """ModelScope 模型搜索结果（分页）。"""

    items: tuple[ModelSummary, ...]
    total: int
    page: int = 1
    page_size: int = 20


@dataclass(frozen=True, slots=True)
class ModelInfo:
    """ModelScope 模型详情（含 README）。"""

    summary: ModelSummary
    description: str = ""
    readme: str = ""
    organization: str = ""
    frameworks: tuple[str, ...] = ()
    architectures: tuple[str, ...] = ()
    model_types: tuple[str, ...] = ()
    languages: tuple[str, ...] = ()
    revision: str = ""
    created: int = 0
    inference: str = ""


_WEIGHT_SUFFIXES: tuple[str, ...] = (".gguf", ".safetensors", ".ckpt", ".sft", ".pth", ".bin")
"""可执行 / 可转换的权重后缀；只有配置或说明文件的目录视为无效模型。"""


@dataclass(frozen=True, slots=True)
class LocalModel:
    """本地目标目录下已下载（或部分下载）的一个模型目录。"""

    repo: str
    path: Path
    size: int
    files: int
    partial: int = 0
    weights: int = 0

    @property
    def complete(self) -> bool:
        """没有 ``.part`` 残留即视为下载完成。"""
        return self.partial == 0


@dataclass(frozen=True, slots=True)
class ProgressEvent:
    """下载进度事件；供 GUI 等自定义前端复用同一套下载实现。"""

    task: str
    state: Literal["start", "update", "done"]
    completed: int = 0
    total: int = 0


# ---------------------------------------------------------------------- #
# 通用辅助
# ---------------------------------------------------------------------- #
def _normalize_repo(repo: str) -> str:
    """校验并规范化 ``<组织>/<模型名>`` 形式的仓库标识。"""
    cleaned = repo.strip().strip("/")
    parts = cleaned.split("/")
    if len(parts) != 2 or not all(parts):
        raise ModelToolError(f"仓库名应为 <组织>/<模型>，收到: {repo!r}")
    return cleaned


def _source_revision(source: str, revision: str | None) -> str:
    """返回该源使用的版本号（未显式指定时用各源默认分支）。"""
    return revision or _DEFAULT_REVISION[source]


def _api_url(repo: str, source: str, revision: str | None) -> str:
    """构造清单 API 地址。"""
    return _API_URL[source].format(
        repo=quote(repo, safe="/"),
        revision=quote(_source_revision(source, revision), safe=""),
    )


def file_url(repo: str, source: str, revision: str | None, path: str) -> str:
    """构造仓库内文件的下载地址（路径按段编码）。"""
    return _FILE_URL[source].format(
        repo=quote(repo, safe="/"),
        revision=quote(_source_revision(source, revision), safe=""),
        path=quote(path, safe="/"),
    )


def _http_json(
    url: str,
    timeout: float,
    *,
    method: str = "GET",
    payload: Any = None,
) -> Any:
    """请求 JSON 接口；网络 / 解析错误统一转换为 :class:`ModelToolError`。

    ``payload`` 不为 ``None`` 时以 JSON 请求体发送（ModelScope 搜索接口用 ``PUT``）。
    """
    # 惰性导入 urllib 请求链，避免工具发现期给冷启动增加导入成本
    from urllib.request import Request, urlopen

    headers = {"User-Agent": _UA, "Accept": "application/json"}
    body = None
    if payload is not None:
        body = json.dumps(payload).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = Request(url, data=body, headers=headers, method=method)
    try:
        with urlopen(req, timeout=timeout) as resp:
            raw = resp.read()
    except HTTPError as exc:
        raise ModelToolError(f"清单请求失败 HTTP {exc.code}: {url}") from exc
    except (URLError, TimeoutError, OSError) as exc:
        raise ModelToolError(f"清单请求失败: {url}（{exc}）") from exc
    try:
        return json.loads(raw)
    except json.JSONDecodeError as exc:
        raise ModelToolError(f"清单响应不是合法 JSON: {url}") from exc


def _parse_modelscope(data: Any) -> list[ModelFile]:
    """解析 ModelScope ``repo/files`` 响应。"""
    payload = data.get("Data") if isinstance(data, dict) else None
    raw_files = payload.get("Files") if isinstance(payload, dict) else None
    if not isinstance(raw_files, list):
        message = data.get("Message") if isinstance(data, dict) else ""
        raise ModelToolError(f"ModelScope 清单格式异常{f': {message}' if message else ''}")
    files: list[ModelFile] = []
    for item in raw_files:
        if not isinstance(item, dict) or item.get("Type") == "tree":
            continue
        path = item.get("Path") or item.get("Name")
        if not path:
            continue
        files.append(ModelFile(str(path), int(item.get("Size") or 0), str(item.get("Sha256") or "")))
    return files


def _parse_hf(data: Any) -> list[ModelFile]:
    """解析 hf-mirror tree 响应（sha256 取 LFS 元数据，普通文件仅 sha1 不校验）。"""
    if not isinstance(data, list):
        raise ModelToolError("hf-mirror 清单格式异常")
    files: list[ModelFile] = []
    for item in data:
        if not isinstance(item, dict) or item.get("type") != "file":
            continue
        path = item.get("path")
        if not path:
            continue
        lfs = item.get("lfs")
        sha256 = str(lfs.get("oid") or "") if isinstance(lfs, dict) else ""
        files.append(ModelFile(str(path), int(item.get("size") or 0), sha256))
    return files


def _as_int(value: Any) -> int:
    """把接口返回值宽松转换为非负整数（缺失 / 非数字均为 0）。"""
    try:
        return max(int(value), 0)
    except (TypeError, ValueError):
        return 0


def _as_text(value: Any) -> str:
    """把接口返回值宽松转换为字符串。"""
    return value if isinstance(value, str) else ""


def format_timestamp(value: int) -> str:
    """把 Unix 秒转换为 ``YYYY-MM-DD``；无效值返回 ``-``。"""
    if value <= 0:
        return "-"
    try:
        return datetime.fromtimestamp(value).strftime("%Y-%m-%d")
    except (OverflowError, OSError, ValueError):
        return "-"


def _as_tuple(value: Any) -> tuple[str, ...]:
    """把字符串数组转换为去空元组；非数组返回空元组。"""
    if not isinstance(value, list):
        return ()
    return tuple(item for item in value if isinstance(item, str) and item)


def _task_names(value: Any) -> tuple[str, ...]:
    """从 ``Tasks`` 对象数组提取中文（缺失时用英文）任务名。"""
    if not isinstance(value, list):
        return ()
    names: list[str] = []
    for item in value:
        if not isinstance(item, dict):
            continue
        name = _as_text(item.get("ChineseName")) or _as_text(item.get("Name"))
        if name:
            names.append(name)
    return tuple(names)


def _summary_from_item(item: dict[str, Any]) -> ModelSummary:
    """把 ModelScope 列表 / 详情里的模型对象转换为 :class:`ModelSummary`。"""
    name = _as_text(item.get("Name"))
    path = _as_text(item.get("Path"))
    # owner 优先取仓库路径；缺失时回落到接口可能提供的作者 / 发布方字段
    owner = path or _as_text(item.get("Owner")) or _as_text(item.get("Author")) or _as_text(item.get("Publisher"))
    repo = f"{path}/{name}" if path and name else name
    return ModelSummary(
        repo=repo,
        name=name,
        owner=owner,
        chinese_name=_as_text(item.get("ChineseName")),
        downloads=_as_int(item.get("Downloads")),
        stars=_as_int(item.get("Stars")),
        tasks=_task_names(item.get("Tasks")),
        tags=_as_tuple(item.get("Tags")),
        license=_as_text(item.get("License")),
        updated=_as_int(item.get("LastUpdatedTime")),
        storage_size=_as_int(item.get("StorageSize")),
    )


def search_models(
    keyword: str = "",
    page: int = 1,
    page_size: int = 20,
    sort: str = "default",
    timeout: float = _MANIFEST_TIMEOUT,
) -> ModelSearch:
    """搜索 ModelScope 模型（按 ``Name`` 关键字匹配组织或模型名）。

    Parameters
    ----------
    keyword:
        关键字；空串表示浏览全部模型。
    page / page_size:
        页码（从 1 开始）与每页条数（1–100）。
    sort:
        ``default`` 默认排序、``modified`` 最近更新、``created`` 最新发布、
        ``downloads`` 下载最多、``stars`` 星标最多。
    timeout:
        请求超时秒数。

    Raises
    ------
    ModelToolError
        网络失败或响应格式异常。
    """
    if page < 1 or not 1 <= page_size <= 100:
        raise ModelToolError("分页参数非法：page 需 ≥ 1，page_size 需在 1–100 之间")
    payload = {
        "PageSize": page_size,
        "PageNumber": page,
        "SortBy": _MODEL_SORTS.get(sort.casefold(), _MODEL_SORTS["default"]),
        "Target": "",
        "SingleCriterion": (),
        "Name": keyword.strip(),
    }
    data = _http_json(_MODEL_SEARCH_URL, timeout, method="PUT", payload=payload)
    payload_data = data.get("Data") if isinstance(data, dict) else None
    model = payload_data.get("Model") if isinstance(payload_data, dict) else None
    raw_items = model.get("Models") if isinstance(model, dict) else None
    if not isinstance(model, dict) or not isinstance(raw_items, list):
        message = data.get("Message") if isinstance(data, dict) else ""
        raise ModelToolError(f"ModelScope 模型列表格式异常{f': {message}' if message else ''}")
    items = tuple(_summary_from_item(item) for item in raw_items if isinstance(item, dict) and item.get("Name"))
    return ModelSearch(items, _as_int(model.get("TotalCount")), page, page_size)


def search_models_multi(
    keywords: Sequence[str],
    page: int = 1,
    page_size: int = 20,
    sort: str = "default",
    timeout: float = _MANIFEST_TIMEOUT,
) -> ModelSearch:
    """并行搜索多个关键字并按 repo 去重合并。

    分类页需要同时覆盖多个英文家族名（``Qwen-Image`` / ``MiniMax-H3-Image`` /
    ``FLUX`` …），单个中文关键字会漏掉官方仓库。每个关键字只取少量结果再合并，
    保证第一页各家族都有代表；单个关键字失败不影响其它关键字，全部失败才抛错。
    """
    terms = tuple(dict.fromkeys(term.strip() for term in keywords if term.strip()))
    if not terms:
        return search_models("", page, page_size, sort, timeout)
    per_term = max(4, page_size // max(1, len(terms)))
    results: list[ModelSearch] = []
    errors: list[Exception] = []
    with ThreadPoolExecutor(max_workers=min(8, len(terms))) as pool:
        futures = {pool.submit(search_models, term, page, per_term, sort, timeout): term for term in terms}
        for future in as_completed(futures):
            try:
                results.append(future.result())
            except Exception as exc:
                errors.append(exc)
    if not results:
        raise errors[0]
    merged: list[ModelSummary] = []
    seen: set[str] = set()
    total = 0
    for result in results:
        total += result.total
        for item in result.items:
            key = item.repo.casefold()
            if key in seen:
                continue
            seen.add(key)
            merged.append(item)
    return ModelSearch(tuple(merged[:page_size]), total, page, page_size)


def fetch_tasks(timeout: float = _MANIFEST_TIMEOUT) -> tuple[ModelTask, ...]:
    """拉取 ModelScope 的任务类别清单（按领域顺序去重）。

    Raises
    ------
    ModelToolError
        网络失败或响应格式异常。
    """
    data = _http_json(_MODEL_TASKS_URL, timeout)
    payload = data.get("Data") if isinstance(data, dict) else None
    domains = payload.get("Domains") if isinstance(payload, dict) else None
    if not isinstance(domains, list):
        message = data.get("Message") if isinstance(data, dict) else ""
        raise ModelToolError(f"ModelScope 任务列表格式异常{f': {message}' if message else ''}")
    tasks: list[ModelTask] = []
    seen: set[str] = set()
    for domain in domains:
        if not isinstance(domain, dict):
            continue
        domain_label = _as_text(domain.get("DomainChineseName")) or _as_text(domain.get("DomainName"))
        for item in domain.get("Tasks") or ():
            if not isinstance(item, dict):
                continue
            name = _as_text(item.get("Name"))
            if not name or name in seen:
                continue
            seen.add(name)
            tasks.append(ModelTask(name, _as_text(item.get("ChineseName")), domain_label))
    return tuple(tasks)


def fetch_model_info(repo: str, timeout: float = _MANIFEST_TIMEOUT) -> ModelInfo:
    """拉取 ModelScope 模型详情（含 README、任务、框架与许可证）。

    Raises
    ------
    ModelToolError
        仓库名非法、网络失败或响应格式异常。
    """
    repo = _normalize_repo(repo)
    data = _http_json(_MODEL_INFO_URL.format(repo=quote(repo, safe="/")), timeout)
    detail = data.get("Data") if isinstance(data, dict) else None
    if not isinstance(detail, dict) or not detail.get("Name"):
        message = data.get("Message") if isinstance(data, dict) else ""
        raise ModelToolError(f"ModelScope 模型详情格式异常{f': {message}' if message else ''}")
    organization = detail.get("Organization")
    org_name = ""
    if isinstance(organization, dict):
        org_name = _as_text(organization.get("FullName")) or _as_text(organization.get("Name"))
    return ModelInfo(
        summary=_summary_from_item(detail),
        description=_as_text(detail.get("Description")),
        readme=_as_text(detail.get("ReadMeContent")),
        organization=org_name,
        frameworks=_as_tuple(detail.get("Frameworks")),
        architectures=_as_tuple(detail.get("Architectures")),
        model_types=_as_tuple(detail.get("ModelType")),
        languages=_as_tuple(detail.get("Language")),
        revision=_as_text(detail.get("Revision")),
        created=_as_int(detail.get("CreatedTime")),
        inference=_as_text(detail.get("SupportInference")),
    )


# ---------------------------------------------------------------------- #
# 模型系列识别与知名度排序
# ---------------------------------------------------------------------- #
def _series_segments(value: str) -> tuple[str, tuple[str, ...]]:
    """把一段标识拆成 (紧凑串, 词列表)：小写、只保留字母数字，按非字母数字切词。"""
    compact = "".join(char for char in value.casefold() if char.isalnum())
    tokens = tuple(token for token in re.split(r"[^0-9a-z]+", value.casefold()) if token)
    return compact, tokens


def model_series(summary: ModelSummary) -> str:
    """从 repo id / 模型名识别模型系列；识别不出归入「其他」。

    识别规则：owner 段与模型名段分别转小写、只保留字母数字后，按
    :data:`MODEL_SERIES_RANKING` 的顺序逐个系列匹配关键词——某段与关键词
    完全相同、以关键词开头（如 ``qwen3`` 命中 ``qwen``），或首个系列在
    紧凑串上整体前缀命中（如 ``stable-diffusion-xl`` 命中
    ``stablediffusion``）即算命中；先命中排行榜靠前者，全部不中为「其他」。
    """
    raw = summary.repo or summary.name
    if not raw.strip():
        return _OTHER_SERIES
    segments = [_series_segments(part) for part in raw.split("/") if part.strip()]
    for label, patterns in MODEL_SERIES_RANKING:
        for pattern in patterns:
            for compact, tokens in segments:
                if (len(pattern) >= 6 and compact.startswith(pattern)) or any(
                    token == pattern or (len(pattern) >= 3 and token.startswith(pattern)) for token in tokens
                ):
                    return label
    return _OTHER_SERIES


def series_rank(label: str) -> int:
    """系列在知名度排名表中的位次；「其他」与未知系列排在最后。"""
    for index, (name, _patterns) in enumerate(MODEL_SERIES_RANKING):
        if name == label:
            return index
    return len(MODEL_SERIES_RANKING)


def series_options(items: tuple[ModelSummary, ...]) -> tuple[str, ...]:
    """归集当前结果涉及的系列：按知名度排名排序，「其他」始终置末。"""
    labels = {model_series(item) for item in items}
    return tuple(sorted(labels, key=series_rank))


def series_matches(label: str, query: str) -> bool:
    """系列显示名是否匹配查询词（不区分大小写的子串，用于可搜索下拉）。"""
    text = query.strip().casefold()
    return not text or text in label.casefold()


def filter_by_series(items: tuple[ModelSummary, ...], series: str = "") -> tuple[ModelSummary, ...]:
    """按模型系列筛选；空串表示不过滤，按显示名精确匹配（大小写不敏感）。"""
    text = series.strip().casefold()
    if not text:
        return items
    return tuple(item for item in items if model_series(item).casefold() == text)


def sort_by_popularity(items: tuple[ModelSummary, ...]) -> tuple[ModelSummary, ...]:
    """按系列知名度排序（同系列保持服务端返回的原顺序），「其他」置末。"""
    return tuple(sorted(items, key=lambda item: series_rank(model_series(item))))


# ---------------------------------------------------------------------- #
# 本地模型管理
# ---------------------------------------------------------------------- #
def _subdirs(path: Path) -> list[Path]:
    """列出真实子目录（不跟随符号链接）；读取失败时抛出 ``OSError``。"""
    return sorted(entry for entry in path.iterdir() if entry.is_dir() and not entry.is_symlink())


def _has_direct_file(path: Path) -> bool:
    """目录是否直接包含文件（用于区分单级模型目录与组织目录）。"""
    return any(entry.is_file() and not entry.is_symlink() for entry in path.iterdir())


_MANIFEST_NAME = ".fcmd-download.json"
"""下载完成记录：每个文件的期望大小 / sha256 与完成时间。"""

_MANIFEST_VERSION = 1


def download_manifest_path(dest: Path) -> Path:
    """下载完成记录路径（位于模型目录内，随目录一起删除）。"""
    return dest / _MANIFEST_NAME


def read_download_manifest(dest: Path) -> dict[str, Any] | None:
    """读取下载完成记录；文件缺失、损坏或格式不符时返回 ``None``。"""
    try:
        data = json.loads(download_manifest_path(dest).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return data if isinstance(data, dict) and isinstance(data.get("files"), dict) else None


def write_download_manifest(  # noqa: PLR0913, PLR0917 - 记录字段成组传入
    dest: Path,
    repo: str,
    source: str,
    revision: str | None,
    files: Sequence[ModelFile],
    digests: dict[str, str] | None = None,
) -> Path:
    """全部文件下载成功后写入完成记录（大小 + sha256），供下次启动判定已完成。"""
    digests = digests or {}
    entries: dict[str, dict[str, Any]] = {}
    for file in files:
        target = dest / file.path
        try:
            size = target.stat().st_size
        except OSError:
            size = int(file.size or 0)
        entries[file.path] = {
            "size": size,
            "sha256": (digests.get(file.path) or file.sha256 or "").lower(),
        }
    payload = {
        "version": _MANIFEST_VERSION,
        "repo": repo,
        "source": source,
        "revision": _source_revision(source, revision),
        "completed_at": datetime.now().isoformat(timespec="seconds"),
        "files": entries,
    }
    path = download_manifest_path(dest)
    tmp = path.with_name(path.name + ".tmp")
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
    tmp.replace(path)
    return path


def manifest_files_complete(dest: Path, manifest: dict[str, Any] | None) -> bool:
    """记录里的文件是否都在且大小一致（启动时快速判定，不重算 sha256）。"""
    files = (manifest or {}).get("files")
    if not isinstance(files, dict) or not files:
        return False
    for rel_path, info in files.items():
        if not isinstance(info, dict):
            return False
        target = dest / str(rel_path)
        if not target.is_file():
            return False
        expected = info.get("size")
        if isinstance(expected, int) and expected > 0:
            try:
                if target.stat().st_size != expected:
                    return False
            except OSError:
                return False
    return True


def _is_stale_part(path: Path) -> bool:
    """``*.part`` 是否是遗留分片（同名最终文件已存在时视为已完成）。"""
    return path.name.endswith(".part") and path.with_name(path.name[: -len(".part")]).is_file()


def scan_local_models(root: Path) -> list[LocalModel]:
    """扫描 ``root`` 下已下载的模型目录。

    兼容两种布局：

    * ``root/<组织>/<模型>``：下载器写入的两级结构；
    * ``root/<模型>``：手工整理的目录，模型文件直接放在一级目录下。

    顶层目录若直接包含文件即视为模型目录，否则按组织目录展开一层。
    只统计真实文件，不跟随符号链接；含 ``.part`` 的目录标记为未完成。
    目录不存在时返回空列表；目录读取失败（如权限不足）时抛出 ``OSError``，
    由调用方显式提示，而不是静默返回空列表。
    """
    if not root.is_dir():
        return []
    found: list[LocalModel] = []
    for entry in _subdirs(root):
        if _has_direct_file(entry):
            candidates: list[tuple[str, Path]] = [(entry.name, entry)]
        else:
            candidates = [(f"{entry.name}/{child.name}", child) for child in _subdirs(entry)]
        for repo, model_dir in candidates:
            size = 0
            files = 0
            partial = 0
            weights = 0
            for item in model_dir.rglob("*"):
                if item.is_symlink() or not item.is_file() or _is_stale_part(item):
                    continue
                try:
                    item_size = item.stat().st_size
                except OSError:
                    continue
                size += item_size
                files += 1
                if item.name.endswith(".part"):
                    partial += 1
                elif item.suffix.casefold() in _WEIGHT_SUFFIXES:
                    weights += 1
            # 有完成记录且记录里的文件都在、大小一致：忽略残留 .part，直接算已完成。
            if partial and manifest_files_complete(model_dir, read_download_manifest(model_dir)):
                partial = 0
            if files:
                found.append(LocalModel(repo, model_dir, size, files, partial, weights))
    return found


def _local_repo_parts(repo: str) -> tuple[str, ...]:
    """把列表中的模型标识拆成安全路径段（支持一至两级）。"""
    cleaned = repo.strip().strip("/")
    parts = tuple(cleaned.split("/"))
    if not cleaned or len(parts) > 2 or not all(parts):
        raise ModelToolError(f"非法的模型目录标识: {repo!r}")
    return parts


def delete_local_model(root: Path, repo: str) -> Path:
    """删除 ``root`` 下的模型目录（调用方必须已获得用户确认）。

    Raises
    ------
    ModelToolError
        模型标识非法、目标越出根目录或目录不存在。
    """
    base = root.resolve()
    target = root.joinpath(*_local_repo_parts(repo)).resolve()
    if target == base or not target.is_relative_to(base):
        raise ModelToolError(f"拒绝删除目标目录之外的路径: {target}")
    if not target.is_dir():
        raise ModelToolError(f"目录不存在: {target}")
    try:
        shutil.rmtree(target)
    except OSError as exc:
        raise ModelToolError(f"删除失败: {target}（{exc}）") from exc
    return target


def fetch_files(
    repo: str,
    source: str,
    revision: str | None = None,
    timeout: float = _MANIFEST_TIMEOUT,
) -> list[ModelFile]:
    """拉取指定源的仓库文件清单（按路径排序）。

    Parameters
    ----------
    repo:
        ``<组织>/<模型名>``。
    source:
        源名称（``modelscope`` / ``hf-mirror``）。
    revision:
        分支或版本；``None`` 时 ModelScope 用 ``master``、hf-mirror 用 ``main``。
    timeout:
        清单请求超时秒数。

    Raises
    ------
    ModelToolError
        网络失败、仓库不存在或响应格式异常。
    """
    data = _http_json(_api_url(repo, source, revision), timeout)
    files = _parse_modelscope(data) if source == "modelscope" else _parse_hf(data)
    if not files:
        raise ModelToolError(f"{source} 仓库不存在或没有文件: {repo}")
    return sorted(files, key=lambda f: f.path)


def filter_files(
    files: list[ModelFile],
    include: list[str] | None = None,
    exclude: list[str] | None = None,
) -> list[ModelFile]:
    """按 glob 过滤文件（``*`` 可跨目录匹配，如 ``*.safetensors``）。"""
    selected = files
    if include:
        selected = [f for f in selected if any(fnmatch.fnmatch(f.path, pat) for pat in include)]
    if exclude:
        selected = [f for f in selected if not any(fnmatch.fnmatch(f.path, pat) for pat in exclude)]
    return selected


_COMPANION_SUFFIXES = frozenset({".safetensors", ".ckpt", ".sft", ".pth"})
"""随量化一起下载的组件权重后缀（GGUF 之外的 VAE / 文本编码器）。"""

_COMPANION_ROLES = frozenset({"vae", "llm", "clip_l", "clip_g", "t5xxl"})
"""组件角色：只有这些角色会随量化 GGUF 自动下载。"""


def companion_files(files: Sequence[ModelFile]) -> list[ModelFile]:
    """挑出随量化一起下载的组件权重（VAE / CLIP / T5 / 文本编码器）。

    Comfy-Org 等仓库把扩散模型拆成 ``diffusion_models`` + ``vae`` +
    ``text_encoders``，只拉量化 GGUF 会缺 VAE / 文本编码器而无法运行。这里按
    :func:`fcmd.apps.llm._llmpaint.classify_role` 的角色识别（父目录优先）补上
    这些组件，同时排除未量化主模型（体积与 GGUF 重复）和 LoRA 等可选权重。
    """
    # 惰性导入：画图侧的扫描逻辑较重，不能让下载命令的冷启动连带加载
    from fcmd.apps.llm._llmpaint import classify_role

    selected: list[ModelFile] = []
    for file in files:
        path = Path(file.path)
        if path.suffix.lower() not in _COMPANION_SUFFIXES or "mmproj" in path.name.lower():
            continue
        if classify_role(path) in _COMPANION_ROLES:
            selected.append(file)
    return selected


_MMPROJ_PREFERENCE = ("f16", "bf16", "q8_0", "f32")
"""多份 mmproj 时的取用顺序：F16 通用，F32 只是冗长副本（``bf16`` 单独判定）。"""


def _pick_mmproj(candidates: list[ModelFile]) -> list[ModelFile]:
    """从仓库的多个 mmproj 里挑一份随量化下载（unsloth 仓库带 BF16 / F16 / F32 三份）。

    全部都带会把每次下载拖大 1–3 GB，而 llama-server 只需要一份投影器；按
    F16 → BF16 → Q8_0 → F32 → 其它 的顺序取第一个。
    """
    if len(candidates) <= 1:
        return candidates

    def rank(item: ModelFile) -> int:
        name = Path(item.path).name.casefold()
        # ``bf16`` 里也含 ``f16``：先判 bf16，再判 f16，否则 F16 会被 BF16 抢走。
        for marker in ("bf16", "f16", "q8_0", "f32"):
            if marker in name:
                return _MMPROJ_PREFERENCE.index(marker)
        return len(_MMPROJ_PREFERENCE)

    return [min(candidates, key=rank)]


def quant_options(files: list[ModelFile]) -> tuple[QuantOption, ...]:
    """把远端文件按量化标签聚合为可下载选项（分片 + mmproj + 组件权重）。

    只聚合已量化的 GGUF（含 ``UD-`` 动态变体）；没有量化标签的文件
    （README / 未量化 safetensors / F16 全量）不进入选项，供调用方回退到旧的全量过滤。
    每个选项额外带上仓库里的 VAE / 文本编码器组件，避免只下分片导致模型跑不起来。

    ``MTP/`` 草稿头、``imatrix`` / ``mmproj`` 这类辅助 GGUF 不参与聚合：unsloth 仓库
    里它们名字也带 ``Q4_K``，当成量化会给出一个只有附件、没有主模型的假选项。
    """
    mmproj = _pick_mmproj(
        [file for file in files if file.path.lower().endswith(".gguf") and "mmproj" in Path(file.path).name.lower()]
    )
    companions = companion_files(files)
    groups: dict[str, list[ModelFile]] = {}
    tags: dict[str, QuantTag] = {}
    for file in files:
        if not file.path.lower().endswith(".gguf") or is_auxiliary_gguf(file.path):
            continue
        tag = parse_quant_tag(file.path)
        if tag is None:
            continue
        groups.setdefault(tag.raw, []).append(file)
        tags[tag.raw] = tag
    options: list[QuantOption] = []
    for label, shard_files in groups.items():
        tag = tags[label]
        selected = sorted([*shard_files, *mmproj, *companions], key=lambda item: item.path)
        options.append(
            QuantOption(
                label=label,
                family=tag.family,
                dynamic=tag.dynamic,
                files=tuple(selected),
                total_size=sum(item.size for item in selected),
            )
        )
    return tuple(sorted(options, key=lambda option: (-option.total_size, option.label)))


def find_quant_option(options: tuple[QuantOption, ...], requested: str) -> QuantOption | None:
    """按显式量化名选择选项：先精确匹配，再允许同族动态 XL 兜底。"""
    wanted = parse_quant_tag(requested)
    for option in options:
        if wanted is not None and option.label.casefold() == wanted.raw.casefold():
            return option
    if wanted is None:
        return None
    candidates = [
        option
        for option in options
        if option.family == wanted.family
        and (not wanted.variant or option.label.upper().endswith(f"_{wanted.variant}"))
    ]
    if candidates:
        return max(candidates, key=lambda option: option.total_size)
    dynamic = [option for option in options if option.family == wanted.family and option.dynamic]
    return max(dynamic, key=lambda option: option.total_size) if dynamic else None


_GGUF_REPO_SUFFIXES: tuple[str, ...] = ("-GGUF", "-gguf")
"""量化版兄弟仓库的后缀写法（unsloth / ggml-org 等社区惯例）。"""


def sibling_gguf_repo(repo: str, source: SourceName = "auto", revision: str | None = None) -> str | None:
    """同名 ``-GGUF`` 兄弟仓库（仓库里确有量化 GGUF 时返回其标识）。

    纯权重仓库（如 ``unsloth/Qwen4-35B-A3B``）只有 safetensors / tiktoken，量化版
    放在独立的 ``…-GGUF`` 仓库：这时 ``quant_options`` 为空，直接整仓下载会把用户
    拖进上百 GB 的原始权重。下载前先探一次兄弟仓库，能查到就给出可执行提示。

    ``source`` 与清单读取同口径（``auto`` 时按 ModelScope → hf-mirror 依次尝试）；
    两个后缀都不存在 / 没有量化时返回 ``None``。
    """
    owner, _, name = repo.strip().strip("/").partition("/")
    if not owner or not name or name.casefold().endswith("-gguf"):
        return None
    sources = _SOURCES if source == "auto" else (source,)
    for suffix in _GGUF_REPO_SUFFIXES:
        candidate = f"{owner}/{name}{suffix}"
        for src in sources:
            try:
                files = fetch_files(candidate, src, revision)
            except ModelToolError:
                continue
            if quant_options(files):
                return candidate
    return None


def select_download_files(  # noqa: PLR0913 - 下载选择参数成组传入
    files: list[ModelFile],
    *,
    include: list[str] | None = None,
    exclude: list[str] | None = None,
    quant: str | None = None,
    file: str | None = None,
    all_quants: bool = False,
) -> list[ModelFile]:
    """按量化 / 指定文件 / 旧 include-exclude 规则选择下载文件。

    未显式指定 ``quant`` / ``file`` 时默认整仓下载：量化选项只覆盖 GGUF 分片与
    VAE / 文本编码器组件，仓库里的配置、分词器、LoRA 等文件可能被漏掉，
    ``include`` / ``exclude`` 仍可用来做旧口径的超集过滤。
    """
    if file is not None:
        wanted = file.replace("\\", "/")
        selected = [item for item in files if item.path == wanted or item.path.endswith("/" + wanted)]
        if not selected:
            raise ModelToolError(f"仓库中没有文件: {file}")
        return selected
    if quant is not None:
        options = quant_options(files)
        option = find_quant_option(options, quant)
        if option is None:
            available = ", ".join(option.label for option in options) or "无"
            raise ModelToolError(f"未找到量化 {quant}；可选: {available}")
        return list(option.files)
    # ``all_quants`` 与新默认一致（整仓），保留参数仅为兼容旧调用 / 命令行。
    _ = all_quants
    return filter_files(files, include, exclude)


# ---------------------------------------------------------------------- #
# 源选择与测速
# ---------------------------------------------------------------------- #
def _probe_sources(
    repo: str,
    manifests: dict[str, list[ModelFile]],
    revision: str | None,
    timeout: float,
) -> list[tuple[str, UrlProbe]]:
    """对两源共同的最大文件做实测吞吐，返回按评分降序的 (源, 结果)。"""
    from fcmd.infras.net import probe_mirrors  # 惰性导入，避免冷启动连带网络模块

    sizes = {src: {f.path: f.size for f in files} for src, files in manifests.items()}
    common = set.intersection(*(set(paths) for paths in sizes.values()))
    if not common:
        return []
    path = max(common, key=lambda p: max(sizes[src][p] for src in sizes))
    urls = {src: file_url(repo, src, revision, path) for src in manifests}
    probes = probe_mirrors(list(urls.values()), timeout=timeout, user_agent=_UA)
    source_by_url = {url: src for src, url in urls.items()}
    return [(source_by_url[p.url], p) for p in probes]


def select_source(
    repo: str,
    source: SourceName = "auto",
    revision: str | None = None,
    probe_timeout: float = _PROBE_TIMEOUT,
) -> SourceSelection:
    """选择下载源并返回文件清单。

    ``auto`` 时两源清单都拉取，用共同最大文件实测下载吞吐选优；只有一源
    可用时直接使用该源，并保留另一可用源作为单文件失败时的兜底。
    显式指定源时不探测、不使用兜底。

    Raises
    ------
    ModelToolError
        指定源不可用，或 ``auto`` 下所有源均不可用。
    """
    if source != "auto":
        return SourceSelection(source, tuple(fetch_files(repo, source, revision)))

    manifests: dict[str, list[ModelFile]] = {}
    errors: list[str] = []
    for candidate in _SOURCES:
        try:
            manifests[candidate] = fetch_files(repo, candidate, revision)
        except ModelToolError as exc:
            errors.append(str(exc))
    if not manifests:
        raise ModelToolError("所有源均不可用：" + "；".join(errors))

    if len(manifests) == 1:
        only = next(iter(manifests))
        return SourceSelection(only, tuple(manifests[only]))

    probes = _probe_sources(repo, manifests, revision, probe_timeout)
    chosen = next((src for src, probe in probes if probe.ok), _SOURCES[0])
    fallback = next((src for src in _SOURCES if src != chosen and src in manifests), None)
    return SourceSelection(chosen, tuple(manifests[chosen]), fallback, tuple(p for _, p in probes))


def describe_selection(selection: SourceSelection) -> str:
    """选源说明：``auto`` 时附带各源实测吞吐，供 GUI 日志 / 状态栏复用。"""
    parts: list[str] = []
    for probe in selection.probes:
        host = probe.url.split("/")[2]
        label = _SOURCE_BY_HOST.get(host, host)
        if probe.ok:
            parts.append(f"{label} {probe.throughput_kbps / 1024:.1f} MB/s")
        else:
            parts.append(f"{label} 不可用")
    fallback = f"（失败回退 {selection.fallback}）" if selection.fallback else ""
    detail = f"；实测 {'，'.join(parts)}" if parts else ""
    return f"选用源 {selection.source}{fallback}{detail}"


def _print_selection(selection: SourceSelection) -> None:
    """打印测速排名与最终选源。"""
    console = get_console()
    if selection.probes:
        console.print("[bold]源自动选优[/bold]（按实测下载吞吐与延迟排序）")
        for probe in selection.probes:
            label = _SOURCE_BY_HOST.get(probe.url.split("/")[2], probe.url.split("/")[2])
            if probe.ok:
                console.print(f"  {label:<10} 延迟 {probe.latency_ms:.0f} ms  吞吐 {probe.throughput_kbps:.0f} KB/s")
            else:
                console.print(f"  {label:<10} 不可用（{probe.reason}）")
    suffix = f"（单文件失败回退 {selection.fallback}）" if selection.fallback else ""
    console.print(f"选用源: [cyan]{selection.source}[/cyan]{suffix}")


# ---------------------------------------------------------------------- #
# 下载
# ---------------------------------------------------------------------- #
def _part_path(final: Path) -> Path:
    """断点续传临时文件路径。"""
    return final.with_name(final.name + ".part")


def _cleanup_stale_parts(dest: Path, files: Sequence[ModelFile]) -> None:
    """删除最终文件旁遗留的 ``.part``；仍在下载（最终文件不存在）的不动。"""
    for file in files:
        final = dest / file.path
        part = _part_path(final)
        if final.is_file() and part.is_file():
            part.unlink(missing_ok=True)


def _check_stop(should_stop: Callable[[], bool] | None) -> None:
    """外部要求取消时抛出 :class:`DownloadCancelled`。"""
    if should_stop is not None and should_stop():
        raise DownloadCancelled("下载已取消（已保留 .part 以便续传）")


def _sha256_file(
    path: Path,
    progress: Any = None,
    task: Any = None,
    should_stop: Callable[[], bool] | None = None,
) -> str:
    """计算文件 sha256；传入 progress/task 时同步刷新校验进度。"""
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(_CHUNK_SIZE), b""):
            _check_stop(should_stop)
            digest.update(chunk)
            if progress is not None and task is not None:
                progress.update(task, advance=len(chunk))
    return digest.hexdigest()


def _stream_to_part(  # noqa: PLR0913, PLR0917
    url: str,
    part: Path,
    start: int,
    progress: Any,
    file_task: Any,
    overall_task: Any,
    should_stop: Callable[[], bool] | None = None,
) -> None:
    """把 URL 流式写入 ``.part``，支持 Range 续传与进度刷新。"""
    from urllib.request import Request, urlopen

    _check_stop(should_stop)
    headers = {"User-Agent": _UA}
    if start:
        headers["Range"] = f"bytes={start}-"
    req = Request(url, headers=headers)
    with urlopen(req, timeout=_STREAM_TIMEOUT) as resp:
        status = getattr(resp, "status", 200)
        mode = "ab" if start else "wb"
        if start and status != 206:
            # 服务端忽略 Range：从头写，并把已计入的续传偏移回退掉
            mode = "wb"
            progress.update(file_task, completed=0)
            progress.update(overall_task, advance=-start)
            start = 0
        with part.open(mode) as fh:
            while chunk := resp.read(_CHUNK_SIZE):
                _check_stop(should_stop)
                fh.write(chunk)
                progress.update(file_task, advance=len(chunk))
                progress.update(overall_task, advance=len(chunk))


def _download_one(  # noqa: PLR0913, PLR0917
    repo: str,
    file: ModelFile,
    final: Path,
    part: Path,
    selection: SourceSelection,
    revision: str | None,
    verify: bool,
    progress: Any,
    file_task: Any,
    overall_task: Any,
    should_stop: Callable[[], bool] | None = None,
) -> str:
    """下载单个文件：主源失败回退兜底源，完成后校验并原子替换。

    返回该文件的校验码：优先用刚算出的 sha256，清单没给时为空串
    （完成记录只按大小判定）。
    """
    _check_stop(should_stop)
    final.parent.mkdir(parents=True, exist_ok=True)
    digest = file.sha256
    urls = [file_url(repo, selection.source, revision, file.path)]
    if selection.fallback:
        urls.append(file_url(repo, selection.fallback, revision, file.path))

    last_error: Exception | None = None
    for url in urls:
        _check_stop(should_stop)
        start = part.stat().st_size if part.is_file() and file.size else 0
        if file.size and start > file.size:
            part.unlink()
            start = 0
            progress.update(file_task, completed=0)
        if file.size and start == file.size:
            break
        try:
            _stream_to_part(url, part, start, progress, file_task, overall_task, should_stop)
            break
        except (HTTPError, URLError, TimeoutError, OSError) as exc:
            last_error = exc
    else:
        raise ModelToolError(f"下载失败: {last_error}")

    _check_stop(should_stop)
    if file.size and part.is_file() and part.stat().st_size != file.size:
        raise ModelToolError(f"大小不符（期望 {file.size}，实际 {part.stat().st_size}）")

    if verify and file.sha256:
        hash_task = progress.add_task(f"校验 {file.path}", total=file.size or None)
        try:
            actual = _sha256_file(part, progress, hash_task, should_stop)
        finally:
            progress.remove_task(hash_task)
        if actual.lower() != file.sha256.lower():
            part.unlink(missing_ok=True)
            raise ModelToolError("sha256 校验失败，已删除损坏的 .part 文件")
        digest = actual

    part.replace(final)
    return digest


def download_files(  # noqa: PLR0913, PLR0917
    repo: str,
    files: list[ModelFile],
    dest: Path,
    selection: SourceSelection,
    revision: str | None = None,
    workers: int = 4,
    verify: bool = True,
    reporter: Callable[[ProgressEvent], None] | None = None,
    should_stop: Callable[[], bool] | None = None,
) -> None:
    """并发下载文件列表。

    Parameters
    ----------
    reporter:
        自定义进度回调；传入时不再渲染 rich 进度条（供 GUI 等前端使用）。
    should_stop:
        返回 ``True`` 时尽快停止下载，已写入的 ``.part`` 保留以便续传。

    Raises
    ------
    DownloadCancelled
        被 ``should_stop`` 取消。
    ModelToolError
        任一文件在全部源上均下载失败，或校验不通过。
    """
    from rich.progress import (
        BarColumn,
        DownloadColumn,
        Progress,
        TextColumn,
        TimeRemainingColumn,
        TransferSpeedColumn,
    )

    console = get_console()
    total = sum(f.size for f in files)
    pending: list[tuple[ModelFile, Path, Path, int]] = []
    done_bytes = 0
    digests: dict[str, str] = {file.path: file.sha256 for file in files if file.sha256}
    for file in files:
        final = dest / file.path
        if final.is_file() and (not file.size or final.stat().st_size == file.size):
            done_bytes += file.size
            continue
        part = _part_path(final)
        start = part.stat().st_size if part.is_file() and file.size else 0
        if file.size and start > file.size:
            part.unlink()
            start = 0
        done_bytes += start
        pending.append((file, final, part, start))

    if not pending:
        # 文件都已存在：补写完成记录并清掉同名最终文件旁遗留的 .part，
        # 下次启动就不会再误判成「未完成」。
        _cleanup_stale_parts(dest, files)
        write_download_manifest(dest, repo, selection.source, revision, files, digests)
        if reporter is None:
            console.print("[green]全部文件已存在，无需下载[/green]")
        return

    failures: list[str] = []
    cancelled = False
    columns = (
        TextColumn("[cyan]{task.description}", justify="left"),
        BarColumn(),
        DownloadColumn(),
        TransferSpeedColumn(),
        TimeRemainingColumn(),
    )
    progress: Any = _ReporterProgress(reporter) if reporter is not None else Progress(*columns, console=console.rich)
    with progress:
        overall_task = progress.add_task("总进度", total=total, completed=done_bytes)
        file_tasks = {
            file.path: progress.add_task(file.path, total=file.size or None, completed=start)
            for file, _, _, start in pending
        }
        with ThreadPoolExecutor(max_workers=max(1, workers)) as pool:
            futures = {
                pool.submit(
                    _download_one,
                    repo,
                    file,
                    final,
                    part,
                    selection,
                    revision,
                    verify,
                    progress,
                    file_tasks[file.path],
                    overall_task,
                    should_stop,
                ): file.path
                for file, final, part, _ in pending
            }
            for future in as_completed(futures):
                path = futures[future]
                try:
                    digest = future.result()
                    if digest:
                        digests[path] = digest
                except DownloadCancelled:
                    cancelled = True
                except (ModelToolError, OSError) as exc:
                    failures.append(f"{path}: {exc}")
                finally:
                    progress.remove_task(file_tasks[path])

    if cancelled:
        raise DownloadCancelled("下载已取消（已保留 .part 以便续传）")
    if failures:
        raise ModelToolError(f"{len(failures)} 个文件下载失败：" + "；".join(failures))
    _cleanup_stale_parts(dest, files)
    write_download_manifest(dest, repo, selection.source, revision, files, digests)


# ---------------------------------------------------------------------- #
# CLI 子命令
# ---------------------------------------------------------------------- #
@fcmd.tool(
    "llmdown",
    subcommand="search",
    help="在 ModelScope 搜索模型",
    description="大模型仓库下载：搜索 / 详情 / 清单 / 多源测速 / 断点续传下载",
)
def search_cmd(
    keyword: str = "",
    page: int = 1,
    limit: int = 20,
    sort: Literal["default", "modified", "created", "downloads", "stars"] = "default",
    series: str = "",
) -> None:
    """在 ModelScope 搜索模型并列出摘要。

    Parameters
    ----------
    keyword:
        搜索关键字（组织或模型名）；留空浏览热门 / 默认排序。
    page:
        页码，从 1 开始。
    limit:
        每页条数（1–100）。
    sort:
        ``default`` 默认排序、``modified`` 最近更新、``created`` 最新发布、
        ``downloads`` 下载最多、``stars`` 星标最多。
    series:
        按模型系列筛选（只作用于当前页），如 ``Llama`` / ``Qwen`` /
        ``DeepSeek``；识别不出系列的条目归入「其他」。
    """
    result = search_models(keyword, page, limit, sort)
    items = filter_by_series(result.items, series)
    if not items:
        get_console().print("[yellow]没有匹配的模型[/yellow]")
        return
    table = Table(title=f"ModelScope 模型（第 {result.page} 页 / 共 {result.total} 条）", box="ascii")
    table.add_column("仓库", style="cyan", no_wrap=True)
    table.add_column("任务", no_wrap=True)
    table.add_column("下载", justify="right", no_wrap=True)
    table.add_column("星标", justify="right", no_wrap=True)
    table.add_column("更新", justify="right", no_wrap=True)
    table.add_column("大小", justify="right", no_wrap=True)
    for item in items:
        table.add_row(
            item.repo,
            "、".join(item.tasks) or "-",
            f"{item.downloads:,}",
            f"{item.stars:,}",
            format_timestamp(item.updated),
            human_size(item.storage_size) if item.storage_size else "-",
        )
    get_console().print(table)


@fcmd.tool(
    "llmdown",
    subcommand="info",
    help="查看 ModelScope 模型详情",
    description="大模型仓库下载：搜索 / 详情 / 清单 / 多源测速 / 断点续传下载",
)
def info_cmd(repo: str, readme: bool = False, limit: int = 2000) -> None:
    """查看模型详情（任务、框架、许可证、README）。

    Parameters
    ----------
    repo:
        仓库标识，如 ``Qwen/Qwen3-Coder-30B-A3B-Instruct``。
    readme:
        额外输出 README 正文（``--readme``）。
    limit:
        README 最大输出字符数（默认 2000）。
    """
    info = fetch_model_info(repo)
    summary = info.summary
    table = Table(title=summary.repo, box="ascii", show_header=False)
    table.add_column("字段", style="cyan", no_wrap=True)
    table.add_column("值")
    rows = (
        ("中文名", summary.chinese_name or "-"),
        ("组织", info.organization or summary.owner or "-"),
        ("任务", "、".join(summary.tasks) or "-"),
        ("框架", "、".join(info.frameworks) or "-"),
        ("架构", "、".join(info.architectures) or "-"),
        ("模型类型", "、".join(info.model_types) or "-"),
        ("语言", "、".join(info.languages) or "-"),
        ("许可证", summary.license or "-"),
        ("下载", f"{summary.downloads:,}"),
        ("星标", f"{summary.stars:,}"),
        ("大小", human_size(summary.storage_size) if summary.storage_size else "-"),
        ("版本", info.revision or "-"),
        ("更新时间", format_timestamp(summary.updated)),
        ("推理支持", info.inference or "-"),
    )
    for name, value in rows:
        table.add_row(name, value)
    get_console().print(table)
    if info.description:
        get_console().print(info.description)
    if readme and info.readme:
        text = info.readme
        if len(text) > limit:
            text = text[:limit] + f"\n…（已截断，共 {len(info.readme)} 字符）"
        get_console().print(text)


@fcmd.tool(
    "llmdown",
    subcommand="local",
    help="列出本地已下载的模型目录",
    description="大模型仓库下载：搜索 / 详情 / 清单 / 多源测速 / 断点续传下载",
)
def local_cmd(root: Path | None = None) -> None:
    """列出 ``root`` 下已下载的模型及占用空间。

    Parameters
    ----------
    root:
        模型根目录，默认取统一模型目录（``_llmconfig.models_dir``）。
    """
    base = root if root is not None else _llmconfig.models_dir()
    models = scan_local_models(base)
    if not models:
        get_console().print(f"[yellow]{base} 下没有已下载的模型[/yellow]")
        return
    table = Table(title=f"本地模型（{base}）", box="ascii")
    table.add_column("仓库", style="cyan", no_wrap=True)
    table.add_column("大小", justify="right", no_wrap=True)
    table.add_column("文件", justify="right", no_wrap=True)
    table.add_column("状态", no_wrap=True)
    table.add_column("路径")
    for model in models:
        status = "[green]完整[/green]" if model.complete else f"[yellow]未完成（{model.partial} 个 .part）[/yellow]"
        table.add_row(model.repo, human_size(model.size), str(model.files), status, str(model.path))
    get_console().print(table)


@fcmd.tool(
    "llmdown",
    subcommand="files",
    help="列出模型仓库文件清单（auto 时两源测速选优）",
    description="大模型仓库下载：清单 / 多源测速 / 断点续传下载",
)
def list_files_cmd(
    repo: str,
    source: SourceName = "auto",
    revision: str | None = None,
    include: list[str] | None = None,
    exclude: list[str] | None = None,
) -> None:
    """列出文件清单，并按 include/exclude glob 过滤。

    Parameters
    ----------
    repo:
        仓库标识，如 ``Qwen/Qwen3-Coder-30B-A3B-Instruct``。
    source:
        ``auto`` 两源测速选优；也可指定 ``modelscope`` / ``hf-mirror``。
    revision:
        分支或版本，默认按源取 ``master`` / ``main``。
    include:
        仅保留匹配的 glob（空格分隔多个），如 ``*.safetensors`` ``*.json``。
    exclude:
        排除匹配的 glob。
    """
    repo = _normalize_repo(repo)
    selection = select_source(repo, source, revision)
    _print_selection(selection)
    selected = filter_files(list(selection.files), include, exclude)
    if not selected:
        raise ModelToolError("过滤后没有文件，请检查 --include / --exclude")

    table = Table(title=f"{repo} 文件清单", box="ascii")
    table.add_column("文件", style="cyan", no_wrap=True)
    table.add_column("大小", justify="right", no_wrap=True)
    table.add_column("SHA256", no_wrap=True)
    for file in selected:
        table.add_row(file.path, human_size(file.size), file.sha256[:12] or "-")
    get_console().print(table)
    total = sum(f.size for f in selected)
    get_console().print(f"共 {len(selected)} 个文件，合计 {human_size(total)}")


@fcmd.tool(
    "llmdown",
    subcommand="mirror",
    help="对两源同名文件实测下载吞吐并排名",
    description="大模型仓库下载：清单 / 多源测速 / 断点续传下载",
)
def mirror_cmd(repo: str, revision: str | None = None) -> None:
    """实测 ModelScope 与 hf-mirror 的下载吞吐并输出排名。

    Parameters
    ----------
    repo:
        仓库标识，如 ``Qwen/Qwen3-Coder-30B-A3B-Instruct``。
    revision:
        分支或版本，默认按源取 ``master`` / ``main``。
    """
    repo = _normalize_repo(repo)
    selection = select_source(repo, "auto", revision)
    if not selection.probes:
        get_console().print("[yellow]两源没有共同文件，无法同文件测速[/yellow]")
        return

    table = Table(title=f"{repo} 源测速", box="ascii")
    table.add_column("源", style="cyan", no_wrap=True)
    table.add_column("状态", justify="center", no_wrap=True)
    table.add_column("延迟", justify="right", no_wrap=True)
    table.add_column("吞吐", justify="right", no_wrap=True)
    for probe in selection.probes:
        host = probe.url.split("/")[2]
        source = _SOURCE_BY_HOST.get(host, host)
        status = "[green]可用[/green]" if probe.ok else f"[red]{probe.reason}[/red]"
        latency = f"{probe.latency_ms:.0f} ms" if probe.ok else "-"
        throughput = f"{probe.throughput_kbps:.0f} KB/s" if probe.ok else "-"
        table.add_row(source, status, latency, throughput)
    get_console().print(table)
    _print_selection(selection)


@fcmd.tool(
    "llmdown",
    subcommand="download",
    help="下载模型仓库（多源选优 + 进度速度 + 断点续传）",
    description="大模型仓库下载：清单 / 多源测速 / 断点续传下载",
)
def download_cmd(  # noqa: PLR0913, PLR0917
    repo: str,
    dest: Path | None = None,
    source: SourceName = "auto",
    revision: str | None = None,
    include: list[str] | None = None,
    exclude: list[str] | None = None,
    quant: str | None = None,
    file: str | None = None,
    all_quants: bool = False,
    workers: int = 4,
    verify: bool = True,
) -> None:
    """下载仓库文件到目标目录。

    Parameters
    ----------
    repo:
        仓库标识，如 ``Qwen/Qwen3-Coder-30B-A3B-Instruct``。
    dest:
        目标目录，默认 ``<模型目录>/<组织>/<模型>``（模型目录见 ``llmenv show``）。
    source:
        ``auto`` 两源测速选优；也可指定 ``modelscope`` / ``hf-mirror``。
    revision:
        分支或版本，默认按源取 ``master`` / ``main``。
    include:
        仅下载匹配的 glob（空格分隔多个），如 ``*.safetensors``。
    exclude:
        排除匹配的 glob。
    quant:
        只下载指定量化（如 ``UD-Q4_K_XL``，含同仓库的 VAE / 文本编码器组件）。
    file:
        只下载指定文件（仓库内路径或文件名）。
    all_quants:
        兼容旧命令：未指定 ``--quant`` / ``--file`` 时本来就下载整仓，此开关已无额外作用。
    workers:
        并发下载文件数（默认 4）。
    verify:
        有 sha256 时校验（``--no-verify`` 关闭）。
    """
    repo = _normalize_repo(repo)
    selection = select_source(repo, source, revision)
    _print_selection(selection)
    selected = select_download_files(
        list(selection.files),
        include=include,
        exclude=exclude,
        quant=quant,
        file=file,
        all_quants=all_quants,
    )
    if not selected:
        raise ModelToolError("过滤后没有文件，请检查 --include / --exclude")

    target = dest if dest is not None else _llmconfig.models_dir() / repo
    total = sum(f.size for f in selected)
    get_console().print(f"目标目录: {target}\n文件数: {len(selected)}  总大小: {human_size(total)}")
    download_files(repo, selected, target, selection, revision, workers, verify)


@fcmd.main("llmdown")
def main() -> None:
    pass  # pragma: no cover - @fcmd.main 装饰器替换函数体，pass 永不执行


if __name__ == "__main__":  # pragma: no cover
    main()
