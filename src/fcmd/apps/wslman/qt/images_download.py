"""wslman 窗口方法（ADR 0046 P2/P3 机械迁移）。"""

from __future__ import annotations

import fcmd.apps.wslman._wslmanw_qt as _owner

from ._compat import (  # noqa: F401
    Any,
    Distro,
    ImageEntry,
    ItemRow,
    Mapping,
    Path,
    QDialog,
    QListWidgetItem,
    QPushButton,
    QWidget,
    Sequence,
    ThreadPoolExecutor,
    _files,
    _initenv,
    _open,
    threading,
)


class ImagesDownloadMixin:
    """ADR 0046 P2/P3 迁移的窗口方法。"""

    def _on_mirror_changed(self, _index: int) -> None:
        """切换下载源：立刻写回设置并提示（配置只落在设置页，镜像页不再放下拉）。"""
        if 0 <= self.mirror.currentIndex() < len(self.mirror_ids):
            self.set_page_status(
                "settings", f"下载源：{_owner._mirrors.label(self.mirror_ids[self.mirror.currentIndex()])}"
            )
            self._persist_image_view()

    def _on_download_limit_changed(self, _index: int) -> None:
        """调整并发上限：写回设置，并立刻让排队的下载补上新增的槽位。"""
        value = self.download_limit_combo.currentData()
        if not isinstance(value, int):
            return
        self.settings = _owner.w.with_max_downloads(self.settings, value)
        self._persist_settings(self.geometry_text())
        if not self._busy:
            self.set_page_status("settings", f"并发下载：最多 {value} 个")
        self._pump_downloads()

    def _restore_images_cache(self) -> Any:
        """把上次落盘的镜像清单直接铺到列表上（不等网络），返回命中的缓存。

        行卡渲染与实例页的「镜像 xxx」标注推迟到镜像页真正显示时（ADR 0060
        D10）：二十多个镜像 × 上百个图标位图（SVG 渲染）约 100 ms，直接顶慢
        首屏；启动只写数据与状态行，切到镜像页由 :meth:`_open_images_page`
        补渲染（:meth:`_render_images` 是清空重建，幂等）。
        """
        cache = _owner._images.load_cache()
        if cache is None or not cache.entries:
            return None
        self.image_entries = cache.entries
        self._images_from_cache = True
        self._images_note = f"本地缓存 · 更新于 {_owner._images_stamp(cache.fetched_at)}"
        self.images_status.setText("正在载入本地缓存…")
        _owner.QTimer.singleShot(0, self._fill_cached_images)
        self._log(
            f"[镜像列表] 已载入本地缓存：{len(cache.entries)} 个，更新于 {_owner._images_stamp(cache.fetched_at)}"
        )
        return cache

    def _fill_cached_images(self) -> None:
        """首帧后填充缓存行卡：入口可能在切页 / 闭窗后才触发，先把状态看一遍。

        行卡渲染要建二十多个 ``_ImageItemRow``（每行带 SVG 图标位图），约 100 ms；
        只有镜像页真正在显示时才值得付（ADR 0060 D10）。停在实例页 / 文件页时
        把渲染留给切到镜像页的那次 ``_open_images_page``，实例行的「镜像 xxx」
        标注也随之一并补上（:meth:`_refresh_distro_images`）。
        """
        if self._closing or not self.image_entries:
            return
        if self.current_page() != "images":
            # 停在其他页：只把状态行改成「已载入 N 个」，行卡等切页再建（D10）。
            self._images_render_pending = True
            self.images_status.setText(self._images_ready_status())
            return
        self._images_render_pending = False
        self._render_images()
        self._refresh_distro_images()

    def _refresh_image_states(self) -> None:
        """重扫本地状态并重绘行（不重新拉在线清单）。

        下载完成 → 行标签变「已下载」且按钮变「安装」；安装 / 删除实例完成 → 「已安装」
        随之增减。只跑 ``wsl -l -v`` 与下载目录扫描，代价远小于重新联网拉清单。
        """
        if self._closing or not self.image_entries:
            return
        if self._states_busy:
            # 并发下载同时收尾时，合并成一次补扫，避免最后一个完成项漏掉状态。
            self._states_pending = True
            return
        self._states_busy = True
        entries = self.image_entries

        def worker() -> tuple[ImageEntry, ...]:
            return self._mark_local(entries, _owner.cli._build_environment())

        _owner.submit_daemon(
            worker,
            on_done=self._apply_image_states,
            on_error=lambda message: self._log(f"[镜像状态] 刷新失败：{message}"),
            on_finished=self._finish_image_states,
        )

    def _finish_image_states(self) -> None:
        self._states_busy = False
        if self._states_pending and not self._closing:
            self._states_pending = False
            self._refresh_image_states()

    def _apply_image_states(self, entries: tuple[ImageEntry, ...]) -> None:
        if self._closing or not entries:
            return
        self.image_entries = entries
        if self.current_page() == "images":
            self._images_render_pending = False
            self._render_images()
        else:
            # 状态回扫在非镜像页完成时只更新数据，行卡等切页再建（D10）。
            self._images_render_pending = True
            self.images_status.setText(self._images_ready_status())
        self._refresh_distro_images()

    def _manual_update_images(self) -> None:
        """「更新列表」按钮：绕过缓存重新拉取两个在线源（对齐 llmw「更新模型」）。"""
        if self._images_busy:
            self.set_page_status("images", "镜像清单正在更新，请稍候…")
            return
        self.set_page_status("images", "正在更新镜像清单…")
        self._log("[镜像列表] 手动更新：重新获取 wsl --list --online 与官方清单")
        self._load_images(force=True)

    def _set_images_busy(self, busy: bool) -> None:
        """更新镜像清单期间禁用「更新列表」，避免重复拉取。"""
        self._images_busy = busy
        if hasattr(self, "images_refresh"):
            self.images_refresh.setEnabled(not busy)
            self.images_refresh.setText("更新中…" if busy else "更新列表")

    def _load_images(self, *, force: bool = False) -> None:
        if self._images_busy or self._closing:
            return
        # 只有「真正拉过一遍」的列表才跳过重复请求；缓存回显的列表必须继续后台刷新。
        if self.image_entries and not force and not self._images_from_cache:
            return
        self._set_images_busy(True)
        self.images_status.setText(
            "正在更新镜像清单…（跳过缓存，重新拉取 wsl --list --online 与官方清单）"
            if force
            else "正在获取镜像清单…（已显示本地缓存，稍后自动更新）"
            if self.image_entries
            else "正在获取镜像清单…（wsl --list --online 首次较慢，最多等 12 秒）"
        )
        # 镜像源（WSLUI）只影响行卡上的「镜像源 N 个」与下载候选，不进首屏：
        # 它自身还要走两个外部接口，慢 / 不可达时不能拖住整份清单。
        self._load_wslui_catalog(force)
        # 拉清单要跑 ``wsl --list --online`` 再下载官方 JSON，网络不好时会长时间阻塞；
        # 用 ``submit_daemon`` 单开守护线程：结果回来前关窗，进程可以直接退出。
        _owner.submit_daemon(
            lambda: self._images_worker(force),
            on_done=self._apply_images,
            on_error=self._images_error,
            on_finished=lambda: self._set_images_busy(False),
        )

    def _load_wslui_catalog(self, force: bool) -> None:
        """后台加载 WSLUI 镜像源；到货后再重绘一次行卡（不阻塞镜像清单）。"""

        def worker() -> Any:
            # 导入放在后台函数里：``_wslui`` 连带 ``urllib`` / ``ssl`` / ``email``，
            # 不进首屏（镜像源本来就不参与首屏渲染）。
            from fcmd.apps.wslman import _wslui

            return _wslui.load_catalog(force=force)

        _owner.submit_daemon(
            worker,
            on_done=self._apply_wslui_catalog,
            on_error=lambda message: self._log(f"[镜像源] {message}"),
        )

    def _apply_wslui_catalog(self, catalog: Any) -> None:
        """镜像源清单回来：更新缓存对象，必要时补一次重绘与日志。"""
        if self._closing or catalog is None:
            return
        changed = self._wslui_catalog != catalog
        self._wslui_catalog = catalog
        for warning in getattr(catalog, "warnings", ()):
            self._log(f"[镜像源] {warning}")
        if changed and self.image_entries:
            if self.current_page() == "images":
                self._images_render_pending = False
                self._render_images()
            else:
                # 镜像源晚到但用户不在镜像页：只置脏标记，切页时一起重绘（D10）。
                self._images_render_pending = True
                self.images_status.setText(self._images_ready_status())

    def _images_worker(self, force: bool = False) -> tuple[Any, tuple[ImageEntry, ...]]:
        env = _owner.cli._build_environment()
        # 官方清单与本地状态（wsl -l -v / 目录扫描）各自独立：本地状态要等清单才能标注，
        # 先拉清单再标注即可，总耗时 ≈ 清单抓取 + 本地扫描。WSLUI 镜像源不在此链路里，
        # 它由 :meth:`_load_wslui_catalog` 单独加载。
        catalog = _owner._images.collect_images(
            fetch_cli=lambda: _owner.cli._online_rows(env),
            fetch_manifest=_owner.cli._manifest_images,
            force=force,
        )
        return catalog, self._mark_local(catalog.entries, env)

    def _mark_local(self, entries: Any, env: Any) -> tuple[ImageEntry, ...]:
        """标注本地状态：已安装 / 已备份（``wsl`` 侧）+ 已下载（下载目录里的归档）。

        「已备份」按 GUI 的备份目录判定：所有已配置工作目录下的 ``backup`` 子目录。
        不能用 CLI 配置里的 ``backups.dir``——那和 GUI 的「备份」按钮写的路径不是
        同一份配置，否则镜像页的「已备份」会永远为空。
        """
        marked = _owner._images.mark_local_state(
            entries,
            installed=_owner.cli._installed_names(env),
            backups=self._local_backup_names(),
        )
        return _owner.w.mark_downloaded(marked, self._download_dir_path())

    def _local_backup_names(self) -> tuple[str, ...]:
        """GUI 备份目录里的实例名（扫描全部已配置工作目录，兼容迁移后遗留的旧备份）。"""
        return tuple(_owner.w.backup_names(tuple(root / "backup" for root in _owner.w.work_dir_paths(self.settings))))

    def _images_error(self, message: str) -> None:
        kept = "；列表仍是上一次的结果" if self.image_entries else ""
        self.images_status.setText(f"镜像清单获取失败：{message}{kept}")
        self._log(f"[镜像列表] {message}")

    def _apply_images(self, payload: tuple[Any, ...]) -> None:
        # 兼容测试 / 旧调用传入的 (官方清单, 条目, WSLUI 镜像源) 三元组：
        # 第三个元素仍然接受，只是运行时已改由 ``_apply_wslui_catalog`` 单独投递。
        if len(payload) >= 3:
            catalog, entries, wslui = payload[0], payload[1], payload[2]
        else:
            catalog, entries = payload[0], payload[1]
            wslui = None
        self.image_entries = entries
        if wslui is not None:
            self._wslui_catalog = wslui
        self._images_from_cache = catalog.from_cache
        self._images_note = _owner._images_note_text(catalog)
        for warning in catalog.warnings:
            self._log(f"[镜像列表] {warning}")
        for warning in getattr(wslui, "warnings", ()):
            self._log(f"[镜像源] {warning}")
        if self.current_page() == "images":
            self._images_render_pending = False
            self._render_images()
        else:
            # 后台拉取在非镜像页完成时只更新数据与状态行，行卡等切页再建（D10）。
            self._images_render_pending = True
            self.images_status.setText(self._images_ready_status())
        self._refresh_distro_images()

    def _mirror_sources(self, entry: ImageEntry) -> tuple[tuple[str, str], ...]:
        """该条目的全部下载源 ``(名称, URL)``：WSLUI 多源 → 可校验国内镜像 → 官方源。

        与 ``_wslui.wslui_candidates`` 同口径，但不构造下载候选：这里只用于展示，
        折叠行给数量，展开区与 tooltip 给明细。
        """
        from fcmd.apps.wslman import _wslui

        return _owner.w.mirror_sources(entry, _wslui.match_sources(self._wslui_catalog, entry))

    def _mirror_note(self, entry: ImageEntry) -> tuple[str, str]:
        """镜像行副标题后的「镜像源」文案与 tooltip。

        列表未展开时只显示源数量（WSLUI 清单常给同一个镜像十几条源，全铺出来会把
        行卡挤满）；具体哪些源、各自的 URL 在展开区的「镜像源」字段与 tooltip 里。
        """
        if not entry.downloads:
            return "镜像源：wsl --install（无直链）", "该条目只有系统安装来源，没有可直接下载的镜像源"
        pairs = self._mirror_sources(entry)
        return f"镜像源：{len(pairs)} 个", _owner.w.mirror_lines(pairs)

    def _images_ready_status(self) -> str:
        """行卡还没建时的状态行：报「已载入 N 个镜像，进镜像页展开」（D10）。"""
        count = len(self.image_entries)
        note = f" · {self._images_note}" if self._images_note else ""
        return f"已载入 {count} 个镜像{note}，进入镜像页查看"

    def _render_images(self) -> None:
        filter_key = self._image_filter_key
        source = self.image_source.currentData()
        sort_key = self.image_sort.currentData()
        query = self.image_search.text().strip()
        keep = self._selected_image()
        rows = _owner.w.sort_images(
            _owner.w.filter_images(self.image_entries, query=query, filter_key=filter_key, source=source or "all"),
            sort_key if isinstance(sort_key, str) else _owner.w.DEFAULT_IMAGE_SORT,
        )
        self.detach_row_detail("images")
        self.image_list.clear()
        for entry in rows:
            item = _owner.QListWidgetItem(self.image_list)
            mirror_text, mirror_tip = self._mirror_note(entry)
            row = _owner._ImageItemRow(entry, self.image_list, mirror_text=mirror_text, mirror_tip=mirror_tip)
            row.toggleRequested.connect(self._on_image_toggle)
            row.downloadRequested.connect(self._download_entry)
            row.installRequested.connect(self._install_entry)
            # 每行的「取消」只作用于这一项下载，不碰其它并发任务。
            row.cancelRequested.connect(lambda name=entry.name: self._cancel_download(name))
            task = self._downloads.get(entry.name)
            row.set_download_state(
                busy=task is not None,
                active=task is not None,
                queued=task is not None and task.state == "queued",
                enabled=not self._busy,
            )
            if task is not None:
                row.set_metrics(self._download_metrics(task))
            item.setSizeHint(_owner.QSize(0, row.sizeHint().height()))
            self.image_list.setItemWidget(item, row)
        self.image_list.sync_row_widths()
        self.images_status.setText(
            _owner.w.image_status_text(
                self.image_entries,
                len(rows),
                filter_key=filter_key,
                source=source or "all",
                note=self._images_note,
            )
        )
        target = None
        if keep is not None:
            target = next((index for index, entry in enumerate(rows) if entry.name == keep.name), None)
        if target is None and rows:
            target = 0
        if target is not None:
            self.image_list.setCurrentRow(target)
        # 重绘会重写镜像页状态行：有并发下载时改回「正在下载 / 排队」口径。
        self._update_download_status()

    def _on_image_filter_changed(self, key: str) -> None:
        """切换筛选按钮：只重绘列表，不重新拉取在线清单。"""
        if key == self._image_filter_key:
            return
        self._image_filter_key = key
        self._persist_image_view()
        self._render_images()

    def _on_image_sort_changed(self, _index: int) -> None:
        self._persist_image_view()
        self._render_images()

    def _on_image_source_changed(self, _index: int) -> None:
        self._persist_image_view()
        self._render_images()

    def _persist_image_view(self) -> None:
        """筛选 / 排序 / 来源立即写回设置，下次启动恢复上次视角。"""
        self._persist_settings(self.geometry_text())

    def _schedule_image_filter(self) -> None:
        if self._filter_timer is not None:
            self._filter_timer.start()

    def _on_image_selected(self, current: int) -> None:
        self.image_list.sync_selection(current)

    def _on_image_double_clicked(self, item: QListWidgetItem) -> None:
        row = self.image_list.itemWidget(item)
        if isinstance(row, _owner._ImageItemRow):
            self._on_image_toggle(row)

    def _on_image_toggle(self, row: _owner._ImageItemRow) -> None:
        """展开一行并在行下方挂详情；同一时间只展开一行。"""
        self.toggle_row("images", row)

    def _selected_image(self) -> ImageEntry | None:
        item = self.image_list.currentItem()
        row = self.image_list.itemWidget(item) if item is not None else None
        return row.entry if isinstance(row, _owner._ImageItemRow) else None
