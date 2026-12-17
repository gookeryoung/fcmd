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
    cnb_context_from(
        CnbEnv::from_process(),
        || git_remote_url(root, remote),
        |url| git_credential_token(root, url),
    )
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
    wait_release_assets(root, cnb, tag, &expected, 1800, printer)?;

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
        let path = dist.join(name);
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
