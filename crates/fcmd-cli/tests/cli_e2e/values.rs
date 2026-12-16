//! 标识与结构化值工具：id、color、rand、ini、url、xml、ip 契约。

use crate::common::*;

#[test]
fn id_generates_uuids_timestamps_and_random_strings() {
    let (code, stdout, _) = run(&["id", "uuid", "--version", "4", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["version"], 4);
    let uuid = value["data"]["value"].as_str().unwrap();
    let parts: Vec<&str> = uuid.split('-').collect();
    assert_eq!(
        parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
        vec![8, 4, 4, 4, 12]
    );
    assert_eq!(parts[2].chars().next(), Some('4'));

    let (code, stdout, _) = run(&["id", "uuid", "--version", "1", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["version"], 1);
    assert_eq!(
        value["data"]["value"]
            .as_str()
            .unwrap()
            .split('-')
            .nth(2)
            .unwrap()
            .chars()
            .next(),
        Some('1')
    );

    let (code, stdout, _) = run(&["id", "random", "--length", "12", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    let random = value["data"]["value"].as_str().unwrap();
    assert_eq!(random.chars().count(), 12);
    assert!(random.chars().all(|ch| ch.is_ascii_alphanumeric()));

    let (code, stdout, _) = run(&["id", "timestamp", "--fmt", "unix", "--json"]);
    assert_eq!(code, 0);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert!(
        value["data"]["value"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .is_ok()
    );
}

#[test]
fn id_rejects_zero_length() {
    let (code, stdout, _) = run(&["id", "random", "--length", "0", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn color_contract_covers_conversions_and_alias() {
    let (code, stdout, stderr) = run(&["color", "hex2rgb", "#FF8800", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(
        value["data"],
        serde_json::json!({
            "action": "hex2rgb",
            "hex": "#ff8800",
            "r": 255,
            "g": 136,
            "b": 0
        })
    );

    let (code, stdout, _) = run(&["colortool", "rgb2hex", "255", "136", "0"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "#ff8800\n");

    let (code, stdout, stderr) = run(&["color", "rgb2hsl", "255", "136", "0", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "rgb2hsl");
    assert_eq!(value["data"]["h"], 32.0);
    assert_eq!(value["data"]["s"], 100.0);
    assert_eq!(value["data"]["l"], 50.0);

    let (code, stdout, stderr) = run(&["color", "hsl2rgb", "32", "100", "50", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(
        (
            value["data"]["r"].as_u64(),
            value["data"]["g"].as_u64(),
            value["data"]["b"].as_u64()
        ),
        (Some(255), Some(136), Some(0))
    );

    let (code, stdout, _) = run(&["color", "hex2rgb", "#12", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "color.invalid-hex");

    let (code, stdout, _) = run(&["color", "rgb2hex", "256", "0", "0", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(
        parse_json(&stdout)["error"]["code"],
        "color.invalid-component"
    );

    let (code, stdout, _) = run(&["color", "hsl2rgb", "361", "100", "50", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(
        parse_json(&stdout)["error"]["code"],
        "color.invalid-component"
    );
}

#[test]
fn rand_contract_covers_password_number_string_bytes_and_alias() {
    let (code, stdout, stderr) = run(&["rand", "password", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "password");
    assert_eq!(value["data"]["length"], 16);
    assert_eq!(value["data"]["symbols"], true);
    let password = value["data"]["value"].as_str().expect("value 不是字符串");
    assert_eq!(password.chars().count(), 16);
    assert!(password.chars().any(|ch| ch.is_ascii_lowercase()));
    assert!(password.chars().any(|ch| ch.is_ascii_uppercase()));
    assert!(password.chars().any(|ch| ch.is_ascii_digit()));

    let (code, stdout, stderr) = run(&[
        "randtool",
        "password",
        "--length",
        "12",
        "--no-symbols",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["symbols"], false);
    let plain = value["data"]["value"].as_str().unwrap();
    assert_eq!(plain.chars().count(), 12);
    assert!(plain.chars().all(|ch| ch.is_ascii_alphanumeric()));

    let (code, stdout, stderr) = run(&["rand", "number", "-5", "5", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    let number = value["data"]["value"].as_i64().expect("number 不是整数");
    assert!((-5..=5).contains(&number));

    let (code, stdout, _) = run(&["rand", "number", "7", "7"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "7\n");

    let (code, stdout, stderr) = run(&[
        "rand", "string", "--length", "20", "--chars", "ab", "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "string");
    assert_eq!(value["data"]["chars"], "ab");
    let text = value["data"]["value"].as_str().unwrap();
    assert_eq!(text.chars().count(), 20);
    assert!(text.chars().all(|ch| ch == 'a' || ch == 'b'));

    let (code, stdout, stderr) = run(&["rand", "bytes", "8", "--encoding", "hex", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "bytes");
    assert_eq!(value["data"]["length"], 8);
    assert_eq!(value["data"]["encoding"], "hex");
    assert_eq!(value["data"]["value"].as_str().unwrap().len(), 16);

    let (code, stdout, _) = run(&["rand", "password", "--length", "3", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "rand.invalid-length");

    let (code, stdout, _) = run(&["rand", "number", "5", "4", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "rand.invalid-range");
}

#[test]
fn ini_contract_covers_read_write_dry_run_and_alias() {
    let work = temp_work("ini-contract");
    let file = work.join("app.ini");
    std::fs::write(
        &file,
        "; 顶部注释\r\n[server]\r\nhost = old.example\r\nport = 8080\r\n\r\n[logs]\r\nlevel = info\r\n",
    )
    .expect("写 app.ini");
    let path = file.to_str().unwrap();

    let (code, stdout, stderr) = run(&["ini", "list", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(
        parse_json(&stdout)["data"]["sections"],
        serde_json::json!(["server", "logs"])
    );

    let (code, stdout, stderr) = run(&["inifile", "keys", path, "server", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(
        parse_json(&stdout)["data"]["keys"],
        serde_json::json!(["host", "port"])
    );

    let (code, stdout, stderr) = run(&["ini", "get", path, "server", "host"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "old.example\n");

    let (code, stdout, stderr) = run(&["ini", "get", path, "server", "host", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "ini");
    assert_eq!(value["data"]["action"], "get");
    assert_eq!(value["data"]["section"], "server");
    assert_eq!(value["data"]["key"], "host");
    assert_eq!(value["data"]["value"], "old.example");

    let (code, stdout, stderr) = run(&[
        "ini",
        "set",
        path,
        "server",
        "host",
        "new-secret-value",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert!(
        !stdout.contains("new-secret-value"),
        "set 输出不得回显值：{stdout}"
    );
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "set");
    assert_eq!(value["data"]["changed"], true);
    assert!(value["data"].get("dry_run").is_none());
    assert!(
        value["data"].get("value").is_none(),
        "JSON 报告不得包含 value：{stdout}"
    );
    let updated = std::fs::read_to_string(&file).expect("读回 app.ini");
    assert!(
        updated.starts_with("; 顶部注释\r\n"),
        "应保留注释与 CRLF：{updated:?}"
    );
    assert!(
        updated.contains("host = new-secret-value\r\n"),
        "实际内容：{updated:?}"
    );

    let (code, stdout, _) = run(&[
        "ini",
        "set",
        path,
        "server",
        "host",
        "new-secret-value",
        "--json",
    ]);
    assert_eq!(code, 0);
    assert_eq!(parse_json(&stdout)["data"]["changed"], false);

    let (code, stdout, stderr) = run(&[
        "ini",
        "set",
        path,
        "server",
        "port",
        "9090",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["changed"], true);
    assert_eq!(value["data"]["dry_run"], true);
    assert!(
        std::fs::read_to_string(&file)
            .expect("读回")
            .contains("port = 8080"),
        "dry-run 不得写盘"
    );

    let (code, _, stderr) = run(&["ini", "set", path, "cache", "ttl", "60"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let updated = std::fs::read_to_string(&file).expect("读回 app.ini");
    assert!(
        updated.ends_with("\r\n\r\n[cache]\r\nttl = 60\r\n"),
        "新段应追加到文件末尾并保留 CRLF：{updated:?}"
    );

    let (code, stdout, stderr) = run_with_stdin(
        &["ini", "get", "-", "server", "host", "--json"],
        b"[server]\nhost = piped\n",
    );
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["file"], "-");
    assert_eq!(value["data"]["value"], "piped");

    let (code, stdout, _) = run(&["ini", "list", "missing.ini", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ini.missing-file");

    let (code, stdout, _) = run(&["ini", "get", path, "absent", "k", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ini.missing-section");

    let (code, stdout, _) = run(&["ini", "get", path, "server", "absent", "--json"]);
    assert_eq!(code, 3);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ini.missing-key");

    let bad = work.join("bad.ini");
    std::fs::write(&bad, "[server]\nBROKEN LINE\n").expect("写坏 INI");
    let (code, stdout, _) = run(&["ini", "list", bad.to_str().unwrap(), "--json"]);
    assert_eq!(code, 4);
    let value = parse_json(&stdout);
    assert_eq!(value["error"]["code"], "ini.invalid-line");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("第 2 行"),
        "坏行应带行号：{stdout}"
    );

    let (code, stdout, _) = run(&["ini", "set", path, "server", "k", "a\nb", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ini.invalid-value");

    let (code, _, stderr) = run(&["ini", "set", "-", "server", "k", "v"]);
    assert_eq!(code, 2, "set 不接受 - 应是用法错误：{stderr}");
}

#[test]
fn url_contract_covers_parse_query_addquery_baseurl_and_alias() {
    let (code, stdout, stderr) = run(&[
        "url",
        "parse",
        "HTTPS://Example.COM:8443/a/../b?x=1&y=two#top",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "url");
    assert_eq!(
        value["data"],
        serde_json::json!({
            "action": "parse",
            "scheme": "https",
            "netloc": "Example.COM:8443",
            "path": "/a/../b",
            "query": "x=1&y=two",
            "fragment": "top"
        })
    );

    let (code, stdout, stderr) = run(&["url", "parse", "https://example.com/a?x=1"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(
        stdout,
        "scheme: https\nnetloc: example.com\npath: /a\nquery: x=1\nfragment: \n"
    );

    let (code, stdout, stderr) = run(&[
        "urltool",
        "query",
        "https://example.com/p?b=hello+world&b=second",
        "b",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "query");
    assert_eq!(value["data"]["key"], "b");
    assert_eq!(value["data"]["result"], "hello world");

    let (code, stdout, _) = run(&[
        "url",
        "query",
        "https://example.com/p?a=1",
        "missing",
        "--json",
    ]);
    assert_eq!(code, 0);
    assert!(parse_json(&stdout)["data"]["result"].is_null());

    let (code, stdout, _) = run(&["url", "query", "https://example.com/p?a=1", "missing"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "参数不存在: missing\n");

    let (code, stdout, stderr) = run(&[
        "url",
        "addquery",
        "https://example.com/path?a=1#frag",
        "b",
        "hello world",
        "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "addquery");
    assert_eq!(value["data"]["key"], "b");
    assert_eq!(
        value["data"]["result"],
        "https://example.com/path?a=1&b=hello+world#frag"
    );

    let (code, stdout, stderr) = run(&["url", "baseurl", "https://example.com:8443/a?x=1"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "https://example.com:8443\n");

    let (code, stdout, _) = run(&["url", "parse", "", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "url.invalid-url");

    let (code, stdout, _) = run(&["url", "query", "https://example.com/?a=%ZZ", "a", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "url.invalid-encoding");

    let (code, stdout, _) = run(&["url", "baseurl", "example.com/a", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "url.missing-scheme");

    let (code, stdout, _) = run(&["url", "baseurl", "https:/path", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "url.missing-netloc");
}

#[test]
fn xml_contract_covers_pretty_minify_extract_validate_and_alias() {
    let dir = temp_work("xml");
    let file = dir.join("data.xml");
    let path = file.to_str().expect("路径转为 UTF-8");
    std::fs::write(
        &file,
        "<root>\n  <item id=\"a\"> One </item>\n  <item id=\"b\"><title>Two</title></item>\n</root>",
    )
    .expect("写 XML 测试文件");

    let (code, stdout, stderr) = run(&["xmltool", "pretty", path, "--indent", "4", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["tool"], "xml");
    assert_eq!(value["data"]["action"], "pretty");
    assert_eq!(value["data"]["indent"], 4);
    assert_eq!(
        value["data"]["result"],
        "<root>\n    <item id=\"a\"> One </item>\n    <item id=\"b\">\n        <title>Two</title>\n    </item>\n</root>"
    );

    let (code, stdout, stderr) = run(&["xml", "minify", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "minify");
    assert_eq!(
        value["data"]["result"],
        "<root><item id=\"a\"> One </item><item id=\"b\"><title>Two</title></item></root>"
    );

    let (code, stdout, stderr) = run(&["xml", "extract", path, ".//item/@id", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "extract");
    assert_eq!(value["data"]["xpath"], ".//item/@id");
    assert_eq!(value["data"]["result"], serde_json::json!(["a", "b"]));

    let (code, stdout, stderr) = run(&["xml", "extract", path, ".//item/title"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    assert_eq!(stdout, "Two\n");

    let (code, stdout, _) = run(&["xml", "extract", path, ".//missing"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "无命中: .//missing\n");

    let (code, stdout, _) = run(&["xml", "extract", path, ".//item[@id='b']/@id", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        parse_json(&stdout)["data"]["result"],
        serde_json::json!(["b"])
    );

    let (code, stdout, _) = run(&["xml", "extract", path, ".//item[", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "xml.invalid-xpath");

    let (code, stdout, stderr) = run(&["xml", "validate", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "validate");
    assert_eq!(value["data"]["valid"], true);

    let (code, stdout, stderr) =
        run_with_stdin(&["xml", "validate", "-", "--json"], b"<root><a/></root>");
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["file"], "-");
    assert_eq!(value["data"]["valid"], true);

    let (code, stdout, _) = run_with_stdin(
        &["xml", "validate", "-", "--json"],
        b"<root><item id=\"a\"></root>",
    );
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "xml.invalid-syntax");

    let missing = dir.join("missing.xml");
    let (code, _, _) = run(&["xml", "validate", missing.to_str().expect("路径")]);
    assert_eq!(code, 1);
}

#[test]
fn ip_parse_subnet_validate_and_alias() {
    let (code, stdout, stderr) = run(&["ip", "parse", "192.168.1.10", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["action"], "parse");
    assert_eq!(value["data"]["version"], 4);
    assert_eq!(value["data"]["is_private"], true);
    assert_eq!(value["data"]["compressed"], "192.168.1.10");

    let (code, stdout, _) = run(&["iptool", "parse", "::1"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("is_loopback: true"), "实际输出：{stdout}");
    assert!(stdout.contains("compressed: ::1"), "实际输出：{stdout}");

    let (code, stdout, _) = run(&["ip", "subnet", "192.168.1.10", "24", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["network"], "192.168.1.0");
    assert_eq!(value["data"]["netmask"], "255.255.255.0");
    assert_eq!(value["data"]["broadcast"], "192.168.1.255");
    assert_eq!(value["data"]["num_addresses"], "256");
    assert_eq!(value["data"]["host_range"], "192.168.1.1 - 192.168.1.254");

    let (code, stdout, _) = run(&["ip", "subnet", "2001:db8::1", "64", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["network"], "2001:db8::");
    assert_eq!(value["data"]["broadcast"], serde_json::Value::Null);
    assert_eq!(value["data"]["num_addresses"], "18446744073709551616");

    let (code, stdout, _) = run(&["ip", "validate", "not-an-ip", "--json"]);
    assert_eq!(code, 0);
    let value = parse_json(&stdout);
    assert_eq!(value["data"]["valid"], false);

    let (code, stdout, _) = run(&["ip", "parse", "999.1.1.1", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ip.invalid-ip");

    let (code, stdout, _) = run(&["ip", "subnet", "192.168.1.1", "33", "--json"]);
    assert_eq!(code, 4);
    assert_eq!(parse_json(&stdout)["error"]["code"], "ip.invalid-prefix");
}
