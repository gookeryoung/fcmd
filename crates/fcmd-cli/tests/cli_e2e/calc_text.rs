//! 计算与文本类小工具契约：统计、日期、单位、命名、文本、表达式。

use crate::common::*;

#[test]
fn stat_mean_and_summarize_from_stdin() {
    let (code, stdout, stderr) =
        run_with_stdin(&["stat", "mean", "--stdin", "--json"], b"1\n2\n3\n");
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["tool"], "stat");
    assert_eq!(value["data"]["action"], "mean");
    assert_eq!(value["data"]["result"].as_f64(), Some(2.0));

    let (code, stdout, stderr) =
        run_with_stdin(&["stat", "summarize", "--stdin", "--json"], b"1\n2\n3\n");
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("不是合法 JSON");
    assert_eq!(value["data"]["count"], 3);
    assert_eq!(value["data"]["variance"].as_f64(), Some(1.0));
}

#[test]
fn stat_rejects_empty_input() {
    let (code, _, stderr) = run_with_stdin(&["stat", "mean", "--stdin"], b"");
    assert_eq!(code, 4);
    assert!(stderr.contains("数据为空"), "实际 stderr：{stderr}");
}

#[test]
fn date_contract_covers_add_workdays_diff_and_compare() {
    let (code, stdout, stderr) = run(&["date", "add", "2026-01-15", "-7", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "add");
    assert_eq!(value["data"]["result"], "2026-01-08");

    let (code, stdout, stderr) = run(&["date", "workdays", "2026-01-01", "2026-01-05", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], 3);

    let (code, stdout, stderr) = run(&["date", "diff", "2026-01-01", "2026-02-01", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], 31);

    let (code, stdout, stderr) = run(&["date", "compare", "2026-02-01", "2026-01-01", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "after");

    let (code, stdout, _) = run(&["date", "add", "2026-02-30", "1", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn conv_contract_covers_units_temperature_and_datasize() {
    let (code, stdout, stderr) = run(&["conv", "length", "1", "m", "ft", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    let result = value["data"]["result"].as_f64().unwrap();
    assert!((result - 3.280839895013123).abs() < 1e-9);

    let (code, stdout, stderr) = run(&["conv", "temp", "-300", "C", "F", "--json"]);
    assert_eq!(code, 4, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");

    let (code, stdout, stderr) = run(&[
        "conv", "datasize", "1", "GB", "MB", "--base", "decimal", "--json",
    ]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["base"], "decimal");
    assert_eq!(value["data"]["result"], 1000.0);

    let (code, stdout, _) = run(&["conv", "weight", "1", "kg", "nope", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn case_contract_and_old_alias() {
    let (code, stdout, stderr) = run(&["case", "snake", "HTTPServer", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "snake");
    assert_eq!(value["data"]["result"], "http_server");

    let (code, stdout, stderr) = run(&["casetool", "pascal", "hello-world", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "HelloWorld");

    let (code, stdout, stderr) = run(&["case", "kebab", "", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "");
}

#[test]
fn ascii_contract_and_old_alias() {
    let (code, stdout, stderr) = run(&["ascii", "char", "A", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["tool"], "ascii");
    assert_eq!(value["data"]["action"], "char");
    assert_eq!(value["data"]["char"], "A");
    assert_eq!(value["data"]["code"], 65);
    assert_eq!(value["data"]["hex"], "0x41");

    let (code, stdout, stderr) = run(&["asciitool", "code", "0x41", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "code");
    assert_eq!(value["data"]["char"], "A");

    let (code, stdout, stderr) = run(&["ascii", "table", "--start", "65", "--end", "66", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "table");
    let entries = value["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["code"], 65);
    assert_eq!(entries[0]["char"], "A");
    assert_eq!(entries[1]["hex"], "0x42");

    let (code, stdout, _) = run(&["ascii", "char", "AB", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
    assert_eq!(value["error"]["code"], "ascii.invalid-char");

    let (code, stdout, _) = run(&["ascii", "code", "0xD800", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["code"], "ascii.invalid-code");

    let (code, stdout, _) = run(&["ascii", "table", "--start", "126", "--end", "65", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["code"], "ascii.invalid-range");
}

#[test]
fn pad_contract_and_old_alias() {
    let (code, stdout, stderr) = run(&["pad", "left", "hi", "--width", "5", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["tool"], "pad");
    assert_eq!(value["data"]["action"], "left");
    assert_eq!(value["data"]["width"], 5);
    assert_eq!(value["data"]["result"], "hi   ");

    let (code, stdout, stderr) = run(&["padtool", "right", "hi", "--width", "5", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "right");
    assert_eq!(value["data"]["result"], "   hi");

    let (code, stdout, stderr) = run(&["pad", "center", "hi", "--width", "5", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], " hi  ");

    let (code, stdout, stderr) = run(&["pad", "justify", "a b\nc d e", "--width", "7", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "a     b\nc d e  ");

    let (code, stdout, _) = run(&["pad", "left", "hi", "--width", "5"]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim_end_matches(['\r', '\n']), "hi   ");

    let (code, _, _) = run(&["pad", "left", "hi", "--width", "-1"]);
    assert_eq!(code, 2, "负宽度是用法错误");
}

#[test]
fn text_contract_covers_sort_unique_and_case() {
    let dir = temp_work("text-contract");
    let file = dir.join("sample.txt");
    std::fs::write(&file, "banana\napple\nbanana\ncherry\n").expect("写 sample.txt");
    let path = file.to_str().unwrap();

    let (code, stdout, stderr) = run(&["text", "sort", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["action"], "sort");
    assert_eq!(value["data"]["result"], "apple\nbanana\nbanana\ncherry");

    let (code, stdout, stderr) = run(&["text", "sort", path, "--reverse", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "cherry\nbanana\nbanana\napple");

    let (code, stdout, stderr) = run(&["txttool", "unique", path, "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], "banana\napple\ncherry");

    let (code, stdout, stderr) = run(&["text", "case", path, "--mode", "upper", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["mode"], "upper");
    assert_eq!(value["data"]["result"], "BANANA\nAPPLE\nBANANA\nCHERRY\n");

    let missing = dir.join("missing.txt");
    let (code, stdout, _) = run(&["text", "unique", missing.to_str().unwrap(), "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}

#[test]
fn math_contract_covers_eval_sqrt_pow_and_factorial() {
    let (code, stdout, stderr) = run(&["math", "eval", "1 + 2 * 3", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], 7);

    let (code, stdout, stderr) = run(&["mathtool", "eval", "-2 ** 2", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], -4);

    let (code, stdout, stderr) = run(&["math", "sqrt", "16", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"].as_f64(), Some(4.0));

    let (code, stdout, stderr) = run(&["math", "pow", "2", "10", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"].as_f64(), Some(1024.0));

    let (code, stdout, stderr) = run(&["math", "factorial", "5", "--json"]);
    assert_eq!(code, 0, "stderr：{stderr}");
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["data"]["result"], 120);

    let (code, stdout, _) = run(&["math", "eval", "1 / 0", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");

    let (code, stdout, _) = run(&["math", "factorial", "21", "--json"]);
    assert_eq!(code, 4);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(value["error"]["kind"], "data");
}
