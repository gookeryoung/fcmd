//! CNB Release 交互：上下文识别、资产等待 / 取回 / 校验与 HTTP 调用。

use super::*;

#[derive(Debug)]
pub(super) struct CnbContext {
    pub(super) api: String,
    pub(super) slug: String,
    pub(super) token: Option<String>,
}

/// CNB 侧的环境变量：CI 里 slug / 令牌 / API 地址都由平台注入，
/// 只有本机 `--publish` 才需要读 git 远端做兜底。
pub(super) struct CnbEnv {
    pub(super) slug: Option<String>,
    pub(super) token: Option<String>,
    pub(super) api: Option<String>,
}

impl CnbEnv {
    pub(super) fn from_process() -> Self {
        Self::new(
            env_value("CNB_REPO_SLUG_LOWERCASE").or_else(|| env_value("CNB_REPO_SLUG")),
            env_value("CNB_TOKEN"),
            env_value("CNB_API_ENDPOINT"),
        )
    }

    pub(super) fn new(slug: Option<String>, token: Option<String>, api: Option<String>) -> Self {
        let clean = |value: Option<String>| value.filter(|text| !text.trim().is_empty());
        Self {
            slug: clean(slug),
            token: clean(token),
            api: clean(api),
        }
    }
}

pub(super) fn cnb_context(root: &Path, remote: &str) -> Result<CnbContext, FcmdError> {
    cnb_context_local(
        CnbEnv::from_process(),
        || git_remote_url(root, remote),
        |url| git_credential_token(root, url),
    )
}

/// 本机命令（`release` / `--publish` / `--status`）的上下文。
///
/// 只要 git 远端可读，就必须以远端为准：先确认它是 cnb.cool 且解析出 slug，
/// 再与 `CNB_REPO_SLUG*` 对照（不一致直接报错，防止环境里残留其它仓库的变量把
/// 发版请求打到错误仓库）。只有 git 不可用（CI 的 Alpine 镜像里没有 git）时，
/// 才退回「环境变量齐备就够」的捷径，交给 [`cnb_context_from`]。
pub(super) fn cnb_context_local(
    env: CnbEnv,
    remote_url: impl FnOnce() -> Result<String, FcmdError>,
    credential_token: impl FnOnce(&str) -> Option<String>,
) -> Result<CnbContext, FcmdError> {
    let url = match remote_url() {
        Ok(url) => url,
        Err(err) => return cnb_context_from(env, || Err(err), |_| None),
    };
    let slug = parse_cnb_slug(&url).ok_or_else(|| {
        FcmdError::precondition(format!(
            "远端 {url} 不是 cnb.cool，无法上传 CNB Release"
        ))
    })?;
    if let Some(env_slug) = env.slug.as_deref()
        && env_slug != slug
    {
        return Err(FcmdError::precondition(format!(
            "环境变量 CNB_REPO_SLUG={env_slug} 与远端 {url} 的仓库 {slug} 不一致"
        )));
    }
    let api = env
        .api
        .unwrap_or_else(|| "https://api.cnb.cool".to_string());
    let token = env.token.or_else(|| credential_token(&url));
    Ok(CnbContext { api, slug, token })
}

/// 拼出调用 CNB Release API 的上下文。
///
/// slug 与令牌都由平台注入时**完全不碰 git**：musllinux 流水线跑在 Alpine 镜像上，
/// 那里没有 git，而 `--ci wait` / `--ci verify-release` 只需要环境变量加 curl。
/// 缺任一项才回落到读 git 远端，那是本机 `--publish` 的路径。
pub(super) fn cnb_context_from(
    env: CnbEnv,
    remote_url: impl FnOnce() -> Result<String, FcmdError>,
    credential_token: impl FnOnce(&str) -> Option<String>,
) -> Result<CnbContext, FcmdError> {
    let CnbEnv { slug, token, api } = env;
    let api = api.unwrap_or_else(|| "https://api.cnb.cool".to_string());
    if let (Some(slug), Some(token)) = (slug.as_ref(), token.as_ref()) {
        return Ok(CnbContext {
            api,
            slug: slug.clone(),
            token: Some(token.clone()),
        });
    }
    let url = match remote_url() {
        Ok(url) => Some(url),
        // 没有环境变量时无从推断仓库，只能把 git 的失败原样报出来；
        // slug 已有则只是少了令牌兜底，让调用方报「缺少 CNB 令牌」更好懂。
        Err(err) if slug.is_none() => return Err(err),
        Err(_) => None,
    };
    let slug = match slug {
        Some(slug) => slug,
        None => parse_cnb_slug(url.as_deref().unwrap_or_default()).ok_or_else(|| {
            FcmdError::precondition(format!(
                "远端 {} 不是 cnb.cool，无法上传 CNB Release",
                url.as_deref().unwrap_or_default()
            ))
        })?,
    };
    let token = token.or_else(|| url.as_deref().and_then(credential_token));
    Ok(CnbContext { api, slug, token })
}

pub(super) fn env_value(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

pub(super) fn git_remote_url(root: &Path, remote: &str) -> Result<String, FcmdError> {
    let output = gitops::run_git(root, ["remote", "get-url", remote])?;
    if !output.success() {
        return Err(FcmdError::precondition(format!(
            "读不到远端 {remote}：{}",
            gitops::output_summary(&output)
        )));
    }
    Ok(decode_output(&output.stdout).trim().to_string())
}

pub(super) fn parse_cnb_slug(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let rest = url
        .strip_prefix("https://cnb.cool/")
        .or_else(|| url.strip_prefix("http://cnb.cool/"))
        .or_else(|| url.strip_prefix("git@cnb.cool:"))
        .or_else(|| url.strip_prefix("ssh://git@cnb.cool/"))?;
    let slug = rest.strip_suffix(".git").unwrap_or(rest);
    if slug.split('/').count() >= 2 {
        Some(slug.to_string())
    } else {
        None
    }
}

pub(super) fn git_credential_token(root: &Path, url: &str) -> Option<String> {
    let mut child = Command::new("git")
        .args(["credential", "fill"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(stdin) = child.stdin.as_mut()
        && stdin
            .write_all(format!("url={url}\n\n").as_bytes())
            .is_err()
    {
        return None;
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    decode_output(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("password=").map(str::to_string))
}

pub(super) fn wait_release(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    timeout_secs: u64,
    printer: &Printer,
) -> Result<serde_json::Value, FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    printer.ok(format!("等待 CNB Release {tag} 就绪"));
    loop {
        let (status, value) = http_json(root, "GET", &url, Some(token), None)?;
        if status == 200 {
            return Ok(value);
        }
        if status != 404 {
            return Err(FcmdError::failure(format!(
                "查询 CNB Release 失败：HTTP {status}"
            )));
        }
        if Instant::now() >= deadline {
            return Err(FcmdError::failure(format!(
                "等待 Release {tag} 超时（{timeout_secs}s）：先确认 release-linux 流水线是绿的"
            )));
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}

pub(super) fn verify_release_assets(
    release: &serde_json::Value,
    expected: &[String],
) -> Result<(), FcmdError> {
    let names = release["assets"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["name"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let missing = expected
        .iter()
        .filter(|item| !names.contains(item))
        .cloned()
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(FcmdError::failure(format!(
            "Release 缺附件：{}",
            missing.join("、")
        )))
    }
}

/// 等 Release 的附件齐——不是等 Release 存在。三条流水线并行，PyPI 要等它们都挂完
/// 才动手，否则会在「少一个平台」的状态下开写。
pub(super) fn wait_release_assets(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    expected: &[String],
    timeout_secs: u64,
    printer: &Printer,
) -> Result<serde_json::Value, FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    printer.ok(format!("等待 {tag} 的 {} 个附件齐", expected.len()));
    loop {
        let (status, release) = http_json(root, "GET", &url, Some(token), None)?;
        // release-linux 还没跑完 create-release 时接口是 404；这里要等，不是报错。
        if status == 404 {
            if Instant::now() >= deadline {
                return Err(FcmdError::failure(format!(
                    "等 Release 创建超时（{timeout_secs}s）：{tag}"
                )));
            }
            std::thread::sleep(Duration::from_secs(15));
            continue;
        }
        if status != 200 {
            return Err(FcmdError::failure(format!(
                "读 CNB Release 失败：HTTP {status}"
            )));
        }
        let names = asset_names(&release);
        let missing = expected
            .iter()
            .filter(|item| !names.contains(item))
            .cloned()
            .collect::<Vec<_>>();
        if missing.is_empty() {
            return Ok(release);
        }
        if Instant::now() >= deadline {
            return Err(FcmdError::failure(format!(
                "等附件齐超时（{timeout_secs}s）：还缺 {}",
                missing.join("、")
            )));
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PipelineKind {
    Push,
    Tag,
}

impl PipelineKind {
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Push => "cnb/push/",
            Self::Tag => "cnb/tag_push/",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Push => "push 门禁",
            Self::Tag => "tag 发版",
        }
    }

    fn fail_hint(self) -> &'static str {
        match self {
            Self::Push => {
                "修复失败的检查并提交，再重跑 `fcmd release --apply`（尚未打 tag，会沿用同一版本）"
            }
            Self::Tag => {
                "tag 已推送，修复后提高 patch 版本重新发版（`fcmd release --apply --version X.Y.Z`）"
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FailedGate {
    pub(super) name: String,
    pub(super) state: String,
    pub(super) url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GateState {
    Passed,
    Pending(Vec<String>),
    Failed(Vec<FailedGate>),
}

fn status_name(context: &str) -> Option<&str> {
    let start = context.rfind('(')?;
    context[start + 1..].strip_suffix(')')
}

/// 把一次 commit-statuses 返回归类成「全绿 / 还在跑 / 有失败」。
/// 匹配按 `cnb/push/pipeline-N(ci-test)` 里的括号名做，不依赖流水线序号。
pub(super) fn gate_state(
    statuses: &[serde_json::Value],
    kind: PipelineKind,
    names: &[&str],
) -> GateState {
    let mut pending = Vec::new();
    let mut failed = Vec::new();
    for name in names {
        // 同一 context 若返回多条，取 updated_at 最新的一条。
        let mut matched: Option<(String, String, String)> = None;
        for item in statuses {
            let Some(context) = item["context"].as_str() else {
                continue;
            };
            if !context.starts_with(kind.prefix()) || status_name(context) != Some(name) {
                continue;
            }
            let updated = item["updated_at"].as_str().unwrap_or("").to_string();
            let newer = matched
                .as_ref()
                .map(|(_, _, previous)| updated >= *previous)
                .unwrap_or(true);
            if newer {
                matched = Some((
                    item["state"].as_str().unwrap_or("").to_string(),
                    item["target_url"].as_str().unwrap_or("").to_string(),
                    updated,
                ));
            }
        }
        match matched {
            None => pending.push((*name).to_string()),
            Some((state, _, _)) if state == "success" || state == "skipped" => {}
            Some((state, url, _))
                if matches!(
                    state.as_str(),
                    "failure" | "error" | "canceled" | "cancelled"
                ) =>
            {
                failed.push(FailedGate {
                    name: (*name).to_string(),
                    state,
                    url,
                });
            }
            Some(_) => pending.push((*name).to_string()),
        }
    }
    if !failed.is_empty() {
        GateState::Failed(failed)
    } else if !pending.is_empty() {
        GateState::Pending(pending)
    } else {
        GateState::Passed
    }
}

/// 轮询提交状态直到某类流水线全部通过；任一流水线失败立即报错并带日志链接，
/// 不再盲等 Release 附件超时。
pub(super) fn wait_pipeline_gate(
    root: &Path,
    cnb: &CnbContext,
    sha: &str,
    kind: PipelineKind,
    names: &[&str],
    timeout_secs: u64,
    printer: &Printer,
) -> Result<(), FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let url = format!(
        "{}/{}/-/git/commit-statuses/{}",
        cnb.api, cnb.slug, sha
    );
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let short = &sha[..sha.len().min(8)];
    printer.ok(format!(
        "等待 CNB {}：{}（提交 {short}）",
        kind.label(),
        names.join(" / ")
    ));
    let mut last_pending: Option<Vec<String>> = None;
    loop {
        let (status, value) = http_json(root, "GET", &url, Some(token), None)?;
        if status != 200 {
            return Err(FcmdError::failure(format!(
                "查询 CNB 提交状态失败：HTTP {status}"
            )));
        }
        let statuses = value.as_array().cloned().unwrap_or_default();
        match gate_state(&statuses, kind, names) {
            GateState::Passed => {
                printer.ok(format!("CNB {}全绿", kind.label()));
                return Ok(());
            }
            GateState::Failed(failed) => {
                let detail = failed
                    .iter()
                    .map(|item| {
                        if item.url.is_empty() {
                            format!("{} {}", item.name, item.state)
                        } else {
                            format!("{} {}（{}）", item.name, item.state, item.url)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("；");
                return Err(
                    FcmdError::failure(format!("CNB {}未通过：{detail}", kind.label()))
                        .with_code("release.remote-gate-failed")
                        .with_hint(kind.fail_hint()),
                );
            }
            GateState::Pending(pending) => {
                if last_pending.as_ref() != Some(&pending) {
                    printer.ok(format!(
                        "等待 CNB {}：{}",
                        kind.label(),
                        pending.join("、")
                    ));
                    last_pending = Some(pending.clone());
                }
                if Instant::now() >= deadline {
                    return Err(FcmdError::failure(format!(
                        "等 CNB {} 超时（{timeout_secs}s）：仍缺 {}",
                        kind.label(),
                        pending.join("、")
                    ))
                    .with_code("release.remote-gate-timeout")
                    .with_hint(kind.fail_hint()));
                }
                std::thread::sleep(Duration::from_secs(10));
            }
        }
    }
}

pub(super) fn curl_ready() -> bool {
    let program = curl_program();
    Path::new(program).is_file() || command_available(program)
}

pub(super) fn download_asset(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    name: &str,
    dest: &Path,
) -> Result<(), FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let url = format!(
        "{}/{}/-/releases/download/{}/{}",
        cnb.api, cnb.slug, tag, name
    );
    let (status, redirect, bytes) = http_request_full(root, "GET", &url, Some(token), None, None)?;
    let body = if (300..400).contains(&status) {
        // 大文件走 302 跳到对象存储。第二次不带令牌：curl 会把自定义头原样带到跳转目标，
        // 那等于把 CNB 令牌交出去；签过名的临时地址本来就够用。
        if redirect.is_empty() {
            return Err(FcmdError::failure(format!(
                "下载 {name} 失败：HTTP {status} 没有跳转地址"
            )));
        }
        let (status, _, bytes) = http_request_full(root, "GET", &redirect, None, None, None)?;
        if status != 200 {
            return Err(FcmdError::failure(format!(
                "下载 {name} 失败：跳转后 HTTP {status}"
            )));
        }
        bytes
    } else if status == 200 {
        bytes
    } else {
        return Err(FcmdError::failure(format!(
            "下载 {name} 失败：HTTP {status}"
        )));
    };
    fs::write(dest, &body)
        .map_err(|err| FcmdError::failure(format!("写不了 {}：{err}", dest.display())))?;
    Ok(())
}

/// 查询 tag 对应的 Release；404 返回 `None`（还没建）。
pub(super) fn fetch_release(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
) -> Result<Option<serde_json::Value>, FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let url = format!("{}/{}/-/releases/tags/{}", cnb.api, cnb.slug, tag);
    let (status, value) = http_json(root, "GET", &url, Some(token), None)?;
    match status {
        200 => Ok(Some(value)),
        404 => Ok(None),
        other => Err(FcmdError::failure(format!(
            "读 CNB Release 失败：HTTP {other}"
        ))),
    }
}

pub(super) fn release_id(release: &serde_json::Value) -> Option<String> {
    match &release["id"] {
        serde_json::Value::String(id) if !id.is_empty() => Some(id.clone()),
        serde_json::Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

/// 取已有 Release；不存在则以草稿创建（上传完再 PATCH 发布）。返回 `(release, created)`。
pub(super) fn ensure_release(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    name: &str,
    body: &str,
) -> Result<(serde_json::Value, bool), FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    if let Some(release) = fetch_release(root, cnb, tag)? {
        return Ok((release, false));
    }
    let url = format!("{}/{}/-/releases", cnb.api, cnb.slug);
    let payload = serde_json::json!({
        "tag_name": tag,
        "target_commitish": DEFAULT_BRANCH,
        "name": name,
        "body": body,
        "draft": true,
        "prerelease": false,
        "make_latest": "true",
    });
    let (status, value) = http_json(root, "POST", &url, Some(token), Some(&payload))?;
    if !(200..300).contains(&status) || release_id(&value).is_none() {
        return Err(FcmdError::failure(format!(
            "创建 CNB Release {tag} 失败：HTTP {status}"
        ))
        .with_code("release.upload-failed"));
    }
    Ok((value, true))
}

/// 上传单个附件：申请上传地址 → PUT 文件（不带令牌）→ POST 确认。
pub(super) fn upload_release_asset(
    root: &Path,
    cnb: &CnbContext,
    release: &serde_json::Value,
    path: &Path,
) -> Result<(), FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let id = release_id(release)
        .ok_or_else(|| FcmdError::failure("CNB Release 缺少 id").with_code("release.upload-failed"))?;
    let name = file_label(path);
    let size = fs::metadata(path)
        .map_err(|err| FcmdError::failure(format!("读不了 {}：{err}", path.display())))?
        .len();
    let url = format!(
        "{}/{}/-/releases/{id}/asset-upload-url",
        cnb.api, cnb.slug
    );
    let payload = serde_json::json!({
        "asset_name": name,
        "size": size,
        "overwrite": true,
        "ttl": 0,
    });
    let (status, value) = http_json(root, "POST", &url, Some(token), Some(&payload))?;
    if !(200..300).contains(&status) {
        return Err(FcmdError::failure(format!(
            "申请上传地址失败（{name}）：HTTP {status}"
        ))
        .with_code("release.upload-failed"));
    }
    let upload_url = value["upload_url"].as_str().unwrap_or_default();
    let verify_url = value["verify_url"].as_str().unwrap_or_default();
    if upload_url.is_empty() || verify_url.is_empty() {
        return Err(FcmdError::failure(format!(
            "CNB 没有返回 {name} 的上传地址"
        ))
        .with_code("release.upload-failed"));
    }
    // 预签名上传地址不带令牌：与下载 302 同理，自定义 Authorization 头不能外带。
    let (status, _, _) = http_request_full(root, "PUT", upload_url, None, None, Some(path))?;
    if !(200..300).contains(&status) {
        return Err(FcmdError::failure(format!(
            "上传 {name} 失败：HTTP {status}"
        ))
        .with_code("release.upload-failed"));
    }
    let verify = if verify_url.starts_with("http://") || verify_url.starts_with("https://") {
        verify_url.to_string()
    } else {
        format!(
            "{}/{}",
            cnb.api.trim_end_matches('/'),
            verify_url.trim_start_matches('/')
        )
    };
    let separator = if verify.contains('?') { '&' } else { '?' };
    let verify = format!("{verify}{separator}ttl=0");
    let (status, _) = http_json(root, "POST", &verify, Some(token), None)?;
    if !(200..300).contains(&status) {
        return Err(FcmdError::failure(format!(
            "确认上传 {name} 失败：HTTP {status}"
        ))
        .with_code("release.upload-failed"));
    }
    Ok(())
}

/// 上传完成后把草稿 Release 发布出去（已存在的 Release 不动）。
pub(super) fn publish_release(
    root: &Path,
    cnb: &CnbContext,
    release: &serde_json::Value,
    name: &str,
    body: &str,
) -> Result<(), FcmdError> {
    let token = cnb
        .token
        .as_deref()
        .ok_or_else(|| FcmdError::precondition("缺少 CNB 令牌"))?;
    let id = release_id(release)
        .ok_or_else(|| FcmdError::failure("CNB Release 缺少 id").with_code("release.upload-failed"))?;
    let url = format!("{}/{}/-/releases/{id}", cnb.api, cnb.slug);
    let payload = serde_json::json!({
        "name": name,
        "body": body,
        "draft": false,
        "prerelease": false,
        "make_latest": "true",
    });
    let (status, _) = http_json(root, "PATCH", &url, Some(token), Some(&payload))?;
    if !(200..300).contains(&status) {
        return Err(FcmdError::failure(format!(
            "发布 CNB Release 失败：HTTP {status}"
        ))
        .with_code("release.upload-failed"));
    }
    Ok(())
}

/// 把别的流水线的产物取回 `dist/`，返回 5 个该上 PyPI 的文件。
///
/// 顺序是「等齐 → 取回 → 按各平台校验和自检」：PyPI 一旦写了就不允许覆盖同版本，
/// 所以宁可在这里多花一次下载，也不要把没校验过的字节推上去。
/// 需要从 Release 取回的文件：产物按「本地没有才取」跳过；校验和文件没有版本前缀，
/// 旧的 `dist/` 里可能留着上一版的同名文件，必须每次从当前 Release 重新取回。
pub(super) fn assets_to_fetch(expected: &[String], local: &[String]) -> Vec<String> {
    expected
        .iter()
        .filter(|name| {
            if name.starts_with("SHA256SUMS") {
                return true;
            }
            let artifact = name.ends_with(".whl")
                || name.ends_with(".tar.gz")
                || name.ends_with(".zip");
            artifact && !local.iter().any(|item| item == *name)
        })
        .cloned()
        .collect()
}

pub(super) fn collect_remote_artifacts(
    root: &Path,
    cnb: &CnbContext,
    tag: &str,
    version: &Version,
    printer: &Printer,
) -> Result<Vec<PathBuf>, FcmdError> {
    let expected = expected_release_assets(version);
    wait_release_assets(root, cnb, tag, &expected, 600, printer)?;

    let dist = root.join("dist");
    fs::create_dir_all(&dist)
        .map_err(|err| FcmdError::failure(format!("创建 dist 失败：{err}")))?;
    let local = local_dist_names(root);
    let remote = assets_to_fetch(&expected, &local);
    for name in &remote {
        download_asset(root, cnb, tag, name, &dist.join(name))?;
    }
    printer.ok(format!("从 Release 取回 {} 个文件", remote.len()));

    verify_checksums(root, version)?;

    Ok(expected_pypi_files(version)
        .iter()
        .map(|name| dist.join(name))
        .collect())
}

/// 解一行 `SHA256SUMS`：`<64 位十六进制>␠␠<文件名>`。格式不对的行直接跳过，
/// 免得把注释或空行当成校验项。
pub(super) fn parse_checksums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (hash, name) = line.split_once("  ")?;
            let name = name.trim_start_matches('*').trim();
            let looks_like_hash = hash.len() == 64 && hash.chars().all(|ch| ch.is_ascii_hexdigit());
            (looks_like_hash && !name.is_empty())
                .then(|| (hash.to_ascii_lowercase(), name.to_string()))
        })
        .collect()
}

/// 用四份清单自检 `dist/`：任何一份对不上，说明取回的文件被截断或串了版本。
pub(super) fn verify_checksums(root: &Path, _version: &Version) -> Result<(), FcmdError> {
    let dist = root.join("dist");
    let mut checked = 0;
    for name in [
        "SHA256SUMS.txt",
        "SHA256SUMS-aarch64.txt",
        "SHA256SUMS-musllinux.txt",
        "SHA256SUMS-windows.txt",
    ] {
        // `--ci checksum` 把清单写在仓库根，`collect` 取回到 dist/；两处都认。
        let in_dist = dist.join(name);
        let path = if in_dist.is_file() {
            in_dist
        } else {
            root.join(name)
        };
        if !path.is_file() {
            return Err(FcmdError::precondition(format!("缺校验和 {name}")));
        }
        let text = fs::read_to_string(&path)
            .map_err(|err| FcmdError::failure(format!("读不了 {name}：{err}")))?;
        for (hash, file) in parse_checksums(&text) {
            let target = dist.join(&file);
            if !target.is_file() {
                return Err(FcmdError::failure(format!(
                    "{name} 里列了 {file}，但 dist/ 里没有"
                )));
            }
            let actual = sha256_file(&target)?;
            if actual != hash {
                return Err(FcmdError::failure(format!(
                    "{file} 校验和不符：{name} 记的是 {hash}，实际 {actual}"
                )));
            }
            checked += 1;
        }
    }
    if checked == 0 {
        return Err(FcmdError::failure("四份校验和都是空的，没法确认产物完整"));
    }
    Ok(())
}

pub(super) fn http_json(
    root: &Path,
    method: &str,
    url: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
) -> Result<(u16, serde_json::Value), FcmdError> {
    let (status, bytes) = http_request(root, method, url, token, body, None)?;
    let value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    Ok((status, value))
}

pub(super) fn http_request(
    root: &Path,
    method: &str,
    url: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
    upload: Option<&Path>,
) -> Result<(u16, Vec<u8>), FcmdError> {
    let (status, _, bytes) = http_request_full(root, method, url, token, body, upload)?;
    Ok((status, bytes))
}

/// 同 [`http_request`]，额外带回 `Location`——下载附件时 CNB 会 302 到对象存储，
/// 调用方要能拿到跳转地址（并且换一次不带令牌的请求）。
pub(super) fn http_request_full(
    root: &Path,
    method: &str,
    url: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
    upload: Option<&Path>,
) -> Result<(u16, String, Vec<u8>), FcmdError> {
    let sequence = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("fcmd-release-{}-{sequence}", std::process::id()));
    fs::create_dir_all(&dir)
        .map_err(|err| FcmdError::failure(format!("创建临时目录失败：{err}")))?;
    let out = dir.join("body.out");
    let config = dir.join("curl.conf");
    let mut text = String::new();
    text.push_str(&format!("url = \"{}\"\n", curl_escape(url)));
    text.push_str(&format!("request = \"{}\"\n", method));
    text.push_str("silent\nshow-error\n");
    text.push_str(&format!(
        "output = \"{}\"\n",
        curl_escape(&out.to_string_lossy())
    ));
    // 两个值用空格隔开：同一个 write-out 里同时取状态码与跳转地址。
    text.push_str("write-out = \"%{http_code} %{redirect_url}\"\n");
    text.push_str("header = \"Accept: application/json\"\n");
    if let Some(token) = token {
        text.push_str(&format!(
            "header = \"Authorization: Bearer {}\"\n",
            curl_escape(token)
        ));
    }
    if let Some(body) = body {
        let body_path = dir.join("body.json");
        let bytes = serde_json::to_vec(body)
            .map_err(|err| FcmdError::internal(format!("序列化请求失败：{err}")))?;
        fs::write(&body_path, bytes)
            .map_err(|err| FcmdError::failure(format!("写请求体失败：{err}")))?;
        text.push_str("header = \"Content-Type: application/json\"\n");
        text.push_str(&format!(
            "data-binary = \"@{}\"\n",
            curl_escape(&body_path.to_string_lossy())
        ));
    }
    if let Some(upload) = upload {
        text.push_str("header = \"Expect:\"\n");
        text.push_str("header = \"Content-Type: application/octet-stream\"\n");
        text.push_str(&format!(
            "upload-file = \"{}\"\n",
            curl_escape(&upload.to_string_lossy())
        ));
    }
    fs::write(&config, text)
        .map_err(|err| FcmdError::failure(format!("写 curl 配置失败：{err}")))?;

    let output = Command::new(curl_program())
        .arg("--config")
        .arg(&config)
        .current_dir(root)
        .fcmd_output()
        .map_err(|err| FcmdError::precondition(format!("无法执行 curl：{err}")))?;
    let stderr = decode_output(&output.stderr).trim().to_string();
    if !output.success() {
        let _ = fs::remove_dir_all(&dir);
        return Err(FcmdError::failure(format!(
            "curl 失败（{}）：{stderr}",
            output.code.unwrap_or(-1)
        )));
    }
    let meta = decode_output(&output.stdout).trim().to_string();
    let (status_text, redirect) = meta.split_once(' ').unwrap_or((meta.as_str(), ""));
    let status = status_text
        .parse::<u16>()
        .map_err(|_| FcmdError::failure(format!("curl 没有返回状态码：{meta}")))?;
    let bytes = fs::read(&out).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);
    Ok((status, redirect.trim().to_string(), bytes))
}

pub(super) fn curl_program() -> &'static str {
    if cfg!(windows) && Path::new(r"C:\Windows\System32\curl.exe").is_file() {
        r"C:\Windows\System32\curl.exe"
    } else {
        "curl"
    }
}

pub(super) fn curl_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(&['\r', '\n'][..], "")
}

pub(super) fn cnb_tag() -> Result<String, FcmdError> {
    std::env::var("CNB_BRANCH")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| FcmdError::precondition("缺少 CNB_BRANCH（tag 名）"))
}
