//! `fcmd csv`：CSV 预览、JSON 双向转换、列筛选与多文件合并。
//!
//! 读取按 RFC 4180 处理引号、转义引号与字段内换行；新建输出统一使用 `\n`，
//! 覆盖已有文件时沿用其 CRLF/LF 风格。行列不足时按空字符串补齐，和旧版 `csvtool` 的行为保持一致。

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use fcmd_core::paths::machine_path;
use fcmd_core::{Ctx, FcmdError, Printer, ToolResult};
use serde::Serialize;
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde_json::Value;

pub const NAME: &str = "csv";

const MAX_COL_WIDTH: usize = 30;
const MAX_INDENT: usize = 16;

#[derive(Debug, Args)]
pub struct CsvArgs {
    #[command(subcommand)]
    pub command: CsvCommand,
}

#[derive(Debug, Subcommand)]
pub enum CsvCommand {
    /// 预览 CSV 前几行
    Show(ShowArgs),
    /// CSV 转 JSON
    ToJson(ToJsonArgs),
    /// JSON 转 CSV
    FromJson(FromJsonArgs),
    /// 按列筛选 CSV
    Select(SelectArgs),
    /// 合并多个 CSV
    Merge(MergeArgs),
}

#[derive(Debug, Args)]
pub struct ShowArgs {
    /// CSV 文件路径
    pub file: PathBuf,
    /// 显示的行数
    #[arg(long, default_value_t = 5)]
    pub rows: usize,
    /// 首行不是表头
    #[arg(long = "no-header")]
    pub no_header: bool,
}

#[derive(Debug, Args)]
pub struct ToJsonArgs {
    /// CSV 文件路径
    pub file: PathBuf,
    /// JSON 缩进空格数
    #[arg(long, default_value_t = 2, allow_hyphen_values = true)]
    pub indent: i64,
}

#[derive(Debug, Args)]
pub struct FromJsonArgs {
    /// JSON 文件路径
    pub file: PathBuf,
    /// 输出 CSV 路径（默认同名 .csv）
    #[arg(long)]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct SelectArgs {
    /// CSV 文件路径
    pub file: PathBuf,
    /// 保留的列名（按输出顺序）
    #[arg(required = true, num_args = 1..)]
    pub columns: Vec<String>,
    /// 输出 CSV 路径（默认打印到标准输出）
    #[arg(long)]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct MergeArgs {
    /// 待合并的 CSV 文件（至少 2 个）
    #[arg(required = true, num_args = 2..)]
    pub files: Vec<PathBuf>,
    /// 合并模式
    #[arg(long, value_enum, default_value_t = MergeMode::Union)]
    pub mode: MergeMode,
    /// 输出 CSV 路径（默认打印到标准输出）
    #[arg(long)]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum MergeMode {
    Union,
    Intersection,
}

impl MergeMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Union => "union",
            Self::Intersection => "intersection",
        }
    }
}

#[derive(Debug, Serialize)]
struct ShowReport {
    action: &'static str,
    file: String,
    rows: usize,
    total_rows: usize,
    returned: usize,
    truncated: bool,
    columns: Vec<String>,
    data: Vec<Vec<String>>,
}

#[derive(Debug, Serialize)]
struct ToJsonReport {
    action: &'static str,
    file: String,
    count: usize,
    rows: Vec<JsonRow>,
}

#[derive(Debug, Serialize)]
struct WriteReport {
    action: &'static str,
    file: String,
    output: String,
    header: Vec<String>,
    rows: Vec<Vec<String>>,
    count: usize,
}

#[derive(Debug, Serialize)]
struct SelectReport {
    action: &'static str,
    file: String,
    output: Option<String>,
    header: Vec<String>,
    rows: Vec<Vec<String>>,
    count: usize,
}

#[derive(Debug, Serialize)]
struct MergeReport {
    action: &'static str,
    files: Vec<String>,
    mode: &'static str,
    output: Option<String>,
    header: Vec<String>,
    rows: Vec<Vec<String>>,
    count: usize,
}

#[derive(Debug, Default)]
struct Table {
    header: Option<Vec<String>>,
    rows: Vec<Vec<String>>,
}

pub fn run(ctx: &Ctx, args: &CsvArgs) -> ToolResult {
    let printer = Printer::new(ctx, NAME);
    match &args.command {
        CsvCommand::Show(args) => run_show(&printer, args),
        CsvCommand::ToJson(args) => run_to_json(&printer, args),
        CsvCommand::FromJson(args) => run_from_json(&printer, args),
        CsvCommand::Select(args) => run_select(&printer, args),
        CsvCommand::Merge(args) => run_merge(&printer, args),
    }
}

fn run_show(printer: &Printer, args: &ShowArgs) -> ToolResult {
    let table = read_table(&args.file, !args.no_header)?;
    let total_rows = table.rows.len();
    let preview: Vec<Vec<String>> = table.rows.iter().take(args.rows).cloned().collect();
    let columns = table.header.clone().unwrap_or_default();
    let returned = preview.len();
    let truncated = returned < total_rows;

    if printer.is_json() {
        printer.data(&ShowReport {
            action: "show",
            file: machine_path(&args.file),
            rows: args.rows,
            total_rows,
            returned,
            truncated,
            columns,
            data: preview,
        });
        return Ok(());
    }

    let rendered = format_table(table.header.as_deref(), &preview);
    printer.block(&format!(
        "{rendered}\n\n共 {total_rows} 行（显示前 {returned} 行）\n"
    ));
    Ok(())
}

fn run_to_json(printer: &Printer, args: &ToJsonArgs) -> ToolResult {
    let table = read_table(&args.file, true)?;
    let rows = table_to_json(table.header.as_deref().unwrap_or(&[]), &table.rows);
    let indent = usize::try_from(args.indent)
        .ok()
        .filter(|indent| *indent <= MAX_INDENT)
        .ok_or_else(|| FcmdError::data("indent 必须在 0..=16 之间"))?;
    if printer.is_json() {
        printer.data(&ToJsonReport {
            action: "to-json",
            file: machine_path(&args.file),
            count: rows.len(),
            rows,
        });
        return Ok(());
    }

    let rendered = render_json(&rows, indent)?;
    printer.block(&format!("{rendered}\n"));
    Ok(())
}

fn run_from_json(printer: &Printer, args: &FromJsonArgs) -> ToolResult {
    let (header, rows) = read_json_table(&args.file)?;
    let output = args
        .output
        .clone()
        .unwrap_or_else(|| args.file.with_extension("csv"));
    write_table(&output, Some(&header), &rows)?;

    let report = WriteReport {
        action: "from-json",
        file: machine_path(&args.file),
        output: machine_path(&output),
        header,
        rows,
        count: 0,
    };
    // count 在构造后按 rows 填，避免再复制一份数据。
    let count = report.rows.len();
    if printer.is_json() {
        printer.data(&WriteReport { count, ..report });
    } else {
        printer.line(format!(
            "转换完成: {} -> {}（{count} 行）",
            args.file.display(),
            output.display()
        ));
    }
    Ok(())
}

fn run_select(printer: &Printer, args: &SelectArgs) -> ToolResult {
    let table = read_table(&args.file, true)?;
    let Some(header) = table.header else {
        if printer.is_json() {
            printer.data(&SelectReport {
                action: "select",
                file: machine_path(&args.file),
                output: args.output.as_ref().map(|path| machine_path(path)),
                header: Vec::new(),
                rows: Vec::new(),
                count: 0,
            });
        } else {
            printer.line("CSV 文件为空");
        }
        return Ok(());
    };

    let mut indices = Vec::with_capacity(args.columns.len());
    for column in &args.columns {
        let index = header
            .iter()
            .position(|name| name == column)
            .ok_or_else(|| FcmdError::data(format!("列不存在: {column}")))?;
        indices.push(index);
    }
    let rows: Vec<Vec<String>> = table
        .rows
        .iter()
        .map(|row| {
            indices
                .iter()
                .map(|index| row.get(*index).cloned().unwrap_or_default())
                .collect()
        })
        .collect();
    let count = rows.len();

    if let Some(output) = &args.output {
        write_table(output, Some(&args.columns), &rows)?;
        if printer.is_json() {
            printer.data(&SelectReport {
                action: "select",
                file: machine_path(&args.file),
                output: Some(machine_path(output)),
                header: args.columns.clone(),
                rows,
                count,
            });
        } else {
            printer.line(format!(
                "筛选完成: {} -> {}（{count} 行）",
                args.file.display(),
                output.display()
            ));
        }
        return Ok(());
    }

    if printer.is_json() {
        printer.data(&SelectReport {
            action: "select",
            file: machine_path(&args.file),
            output: None,
            header: args.columns.clone(),
            rows,
            count,
        });
    } else {
        printer.block(&format!("{}\n", format_table(Some(&args.columns), &rows)));
    }
    Ok(())
}

fn run_merge(printer: &Printer, args: &MergeArgs) -> ToolResult {
    let mut tables = Vec::with_capacity(args.files.len());
    for file in &args.files {
        tables.push(read_table(file, true)?);
    }
    let (header, rows) = merge_tables(&tables, args.mode);
    let count = rows.len();
    let files: Vec<String> = args.files.iter().map(|path| machine_path(path)).collect();

    if let Some(output) = &args.output {
        write_table(output, Some(&header), &rows)?;
        if printer.is_json() {
            printer.data(&MergeReport {
                action: "merge",
                files,
                mode: args.mode.as_str(),
                output: Some(machine_path(output)),
                header,
                rows,
                count,
            });
        } else {
            printer.line(format!(
                "合并完成: {} 个文件 -> {}（{count} 行）",
                args.files.len(),
                output.display()
            ));
        }
        return Ok(());
    }

    if printer.is_json() {
        printer.data(&MergeReport {
            action: "merge",
            files,
            mode: args.mode.as_str(),
            output: None,
            header,
            rows,
            count,
        });
    } else {
        printer.block(&format!("{}\n", format_table(Some(&header), &rows)));
    }
    Ok(())
}

fn read_table(path: &Path, has_header: bool) -> Result<Table, FcmdError> {
    let text = read_utf8(path)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut records = parse_csv(text)?;
    if records.is_empty() {
        return Ok(Table::default());
    }
    if has_header {
        let header = records.remove(0);
        Ok(Table {
            header: Some(header),
            rows: records,
        })
    } else {
        Ok(Table {
            header: None,
            rows: records,
        })
    }
}

fn read_utf8(path: &Path) -> Result<String, FcmdError> {
    if !path.exists() {
        return Err(FcmdError::data(format!("文件不存在: {}", path.display())));
    }
    if !path.is_file() {
        return Err(FcmdError::data(format!("不是普通文件: {}", path.display())));
    }
    fs::read_to_string(path)
        .map_err(|err| FcmdError::failure(format!("无法读取 {}：{err}", path.display())))
}

/// RFC 4180 解析。空行按空记录处理；未闭合的引号在 EOF 时保留已有内容。
fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, FcmdError> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut record_started = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }

        match ch {
            '"' if field.is_empty() => {
                in_quotes = true;
                record_started = true;
            }
            '"' => {
                return Err(FcmdError::data("CSV 中存在未转义的引号".to_string()));
            }
            ',' => {
                record.push(std::mem::take(&mut field));
                record_started = true;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                push_record(&mut records, &mut record, &mut field, &mut record_started);
            }
            '\n' => {
                push_record(&mut records, &mut record, &mut field, &mut record_started);
            }
            _ => {
                field.push(ch);
                record_started = true;
            }
        }
    }

    if record_started || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    Ok(records)
}

fn push_record(
    records: &mut Vec<Vec<String>>,
    record: &mut Vec<String>,
    field: &mut String,
    record_started: &mut bool,
) {
    if *record_started || !record.is_empty() {
        record.push(std::mem::take(field));
        records.push(std::mem::take(record));
    } else {
        // 与 Python csv.reader 一致：单独的空行是空记录。
        records.push(Vec::new());
    }
    *record_started = false;
}

fn write_table(
    path: &Path,
    header: Option<&[String]>,
    rows: &[Vec<String>],
) -> Result<(), FcmdError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|err| FcmdError::failure(format!("无法创建 {}：{err}", parent.display())))?;
    }
    let mut text = String::new();
    if let Some(header) = header {
        write_record(&mut text, header);
    }
    for row in rows {
        write_record(&mut text, row);
    }
    // 覆盖已有文件时沿用它的换行风格（Windows 记事本常见的 CRLF 不被悄悄改掉）。
    if let Ok(existing) = fs::read(path)
        && String::from_utf8_lossy(&existing).contains("\r\n")
    {
        text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    fcmd_core::fsutil::write_atomic(path, text).map_err(|err| {
        let message = format!("无法写入 {}：{err}", path.display());
        if err.is_symlink_precondition() {
            FcmdError::precondition(message).with_hint("检查目标路径的符号链接后重试")
        } else {
            FcmdError::failure(message)
        }
    })
}

fn write_record(out: &mut String, fields: &[String]) {
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        if field.contains([',', '"', '\n', '\r']) {
            out.push('"');
            out.push_str(&field.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(field);
        }
    }
    out.push('\n');
}

#[derive(Debug)]
struct JsonRow(Vec<(String, Value)>);

impl JsonRow {
    #[cfg(test)]
    fn get(&self, key: &str) -> Option<&Value> {
        self.0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }
}

impl Serialize for JsonRow {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

fn table_to_json(header: &[String], rows: &[Vec<String>]) -> Vec<JsonRow> {
    rows.iter()
        .map(|row| {
            let mut entries: Vec<(String, Value)> = Vec::new();
            for (index, key) in header.iter().enumerate() {
                let value = Value::String(row.get(index).cloned().unwrap_or_default());
                if let Some((_, existing)) = entries.iter_mut().find(|(name, _)| name == key) {
                    *existing = value;
                } else {
                    entries.push((key.clone(), value));
                }
            }
            JsonRow(entries)
        })
        .collect()
}

fn read_json_table(path: &Path) -> Result<(Vec<String>, Vec<Vec<String>>), FcmdError> {
    let text = read_utf8(path)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let value: Value = serde_json::from_str(text)
        .map_err(|err| FcmdError::data(format!("不是合法 JSON：{err}")))?;
    let array = value
        .as_array()
        .ok_or_else(|| FcmdError::data("JSON 顶层必须是数组".to_string()))?;
    if array.iter().any(|item| !item.is_object()) {
        return Err(FcmdError::data("JSON 数组元素必须是对象".to_string()));
    }

    // serde_json 的 Map 默认按键排序；这里再用一个保序 visitor 读一遍，
    // 让 CSV 表头按 JSON 对象里键第一次出现的顺序输出。
    let objects: Vec<OrderedObject> = serde_json::from_str(text)
        .map_err(|err| FcmdError::data(format!("JSON 结构不符合对象数组：{err}")))?;

    let mut header: Vec<String> = Vec::new();
    for object in &objects {
        for (key, _) in &object.entries {
            if !header.iter().any(|name| name == key) {
                header.push(key.clone());
            }
        }
    }

    let rows = objects
        .iter()
        .map(|object| {
            header
                .iter()
                .map(|key| {
                    object
                        .entries
                        .iter()
                        .rev()
                        .find(|(name, _)| name == key)
                        .map(|(_, value)| value_to_csv(value))
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    Ok((header, rows))
}

/// 保序对象：只用于 CSV 表头，值仍交给 `serde_json::Value`。
struct OrderedObject {
    entries: Vec<(String, Value)>,
}

impl<'de> Deserialize<'de> for OrderedObject {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct OrderedObjectVisitor;

        impl<'de> Visitor<'de> for OrderedObjectVisitor {
            type Value = OrderedObject;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("一个 JSON 对象")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut entries = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    entries.push((key, value));
                }
                Ok(OrderedObject { entries })
            }
        }

        deserializer.deserialize_map(OrderedObjectVisitor)
    }
}

fn value_to_csv(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(value) => value.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| String::new())
        }
    }
}

fn render_json<T: Serialize>(value: &T, indent: usize) -> Result<String, FcmdError> {
    let spaces = vec![b' '; indent];
    let formatter = serde_json::ser::PrettyFormatter::with_indent(&spaces);
    let mut buffer = Vec::new();
    let mut serializer = serde_json::Serializer::with_formatter(&mut buffer, formatter);
    value
        .serialize(&mut serializer)
        .map_err(|err| FcmdError::internal(format!("序列化 JSON 失败：{err}")))?;
    String::from_utf8(buffer).map_err(|err| FcmdError::internal(format!("JSON 不是 UTF-8：{err}")))
}

fn merge_tables(tables: &[Table], mode: MergeMode) -> (Vec<String>, Vec<Vec<String>>) {
    let headers: Vec<&[String]> = tables
        .iter()
        .map(|table| table.header.as_deref().unwrap_or(&[]))
        .collect();
    let header = match mode {
        MergeMode::Union => {
            let mut merged = Vec::new();
            for header in &headers {
                for column in *header {
                    if !merged.iter().any(|name| name == column) {
                        merged.push(column.clone());
                    }
                }
            }
            merged
        }
        MergeMode::Intersection => {
            let Some(first) = headers.first() else {
                return (Vec::new(), Vec::new());
            };
            first
                .iter()
                .filter(|column| headers.iter().all(|header| header.contains(column)))
                .cloned()
                .collect()
        }
    };

    let mut rows = Vec::new();
    for table in tables {
        let table_header = table.header.as_deref().unwrap_or(&[]);
        let indices: Vec<Option<usize>> = header
            .iter()
            .map(|column| table_header.iter().position(|name| name == column))
            .collect();
        for row in &table.rows {
            rows.push(
                indices
                    .iter()
                    .map(|index| {
                        index
                            .and_then(|index| row.get(index).cloned())
                            .unwrap_or_default()
                    })
                    .collect(),
            );
        }
    }
    (header, rows)
}

fn format_table(header: Option<&[String]>, rows: &[Vec<String>]) -> String {
    if header.is_none() && rows.is_empty() {
        return "（空）".to_string();
    }
    let num_cols = header
        .map(|header| header.len())
        .unwrap_or(0)
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    let mut widths = vec![0_usize; num_cols];
    if let Some(header) = header {
        for (index, cell) in header.iter().enumerate().take(num_cols) {
            widths[index] = widths[index].max(cell.chars().count());
        }
    }
    for row in rows {
        for (index, cell) in row.iter().enumerate().take(num_cols) {
            widths[index] = widths[index].max(cell.chars().count());
        }
    }
    for width in &mut widths {
        *width = (*width).min(MAX_COL_WIDTH);
    }

    let mut lines = Vec::new();
    if let Some(header) = header {
        lines.push(format_row(header, &widths, num_cols));
        lines.push(
            widths
                .iter()
                .map(|width| "-".repeat(*width))
                .collect::<Vec<_>>()
                .join("  "),
        );
    }
    for row in rows {
        lines.push(format_row(row, &widths, num_cols));
    }
    lines.join("\n")
}

fn format_row(row: &[String], widths: &[usize], num_cols: usize) -> String {
    let mut cells = Vec::with_capacity(num_cols);
    for (index, width) in widths.iter().take(num_cols).enumerate() {
        let cell = row.get(index).map(String::as_str).unwrap_or("");
        let truncated: String = if cell.chars().count() > MAX_COL_WIDTH {
            cell.chars().take(MAX_COL_WIDTH - 3).collect::<String>() + "..."
        } else {
            cell.to_string()
        };
        let mut padded = truncated;
        let len = padded.chars().count();
        for _ in len..*width {
            padded.push(' ');
        }
        cells.push(padded);
    }
    cells.join("  ").trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_path(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        std::env::temp_dir().join(format!(
            "fcmd-csv-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn parses_quotes_commas_and_embedded_newlines() {
        let records = parse_csv("a,b\n\"x,y\",\"line1\nline2\"\n").unwrap();
        assert_eq!(records, vec![vec!["a", "b"], vec!["x,y", "line1\nline2"]]);
    }

    #[test]
    fn parses_escaped_quotes_and_crlf() {
        let records = parse_csv("a,\"b\"\"c\"\r\n").unwrap();
        assert_eq!(records, vec![vec!["a", "b\"c"]]);
    }

    #[test]
    fn empty_file_has_no_records_and_blank_line_is_empty_record() {
        assert!(parse_csv("").unwrap().is_empty());
        assert_eq!(parse_csv("\n").unwrap(), vec![Vec::<String>::new()]);
    }

    #[test]
    fn write_quotes_only_when_needed() {
        let mut out = String::new();
        write_record(&mut out, &["a".into(), "x,y".into(), "q\"q".into()]);
        assert_eq!(out, "a,\"x,y\",\"q\"\"q\"\n");
    }

    #[test]
    fn table_formats_and_truncates() {
        let header = vec!["name".to_string(), "long".to_string()];
        let rows = vec![vec![
            "a".to_string(),
            "abcdefghijklmnopqrstuvwxyz123456789".to_string(),
        ]];
        let table = format_table(Some(&header), &rows);
        assert!(table.contains("name"));
        assert!(table.contains("..."));
        assert!(table.contains("--------"));
    }

    #[test]
    fn short_rows_are_padded_when_converting_to_json() {
        let header = vec!["a".to_string(), "b".to_string()];
        let rows = vec![vec!["1".to_string()]];
        let value = table_to_json(&header, &rows);
        assert_eq!(value[0].get("a").and_then(Value::as_str), Some("1"));
        assert_eq!(value[0].get("b").and_then(Value::as_str), Some(""));
    }

    #[test]
    fn merge_union_and_intersection() {
        let a = Table {
            header: Some(vec!["name".into(), "age".into()]),
            rows: vec![vec!["Alice".into(), "30".into()]],
        };
        let b = Table {
            header: Some(vec!["name".into(), "city".into()]),
            rows: vec![vec!["Bob".into(), "LA".into()]],
        };
        let (header, rows) = merge_tables(&[a, b], MergeMode::Union);
        assert_eq!(header, ["name", "age", "city"]);
        assert_eq!(rows, vec![vec!["Alice", "30", ""], vec!["Bob", "", "LA"]]);

        let a = Table {
            header: Some(vec!["name".into(), "age".into(), "city".into()]),
            rows: vec![],
        };
        let b = Table {
            header: Some(vec!["city".into(), "name".into()]),
            rows: vec![],
        };
        let (header, _) = merge_tables(&[a, b], MergeMode::Intersection);
        assert_eq!(header, ["name", "city"]);
    }

    #[test]
    fn json_objects_convert_missing_keys_to_empty() {
        let path = temp_path("data.json");
        fs::write(&path, r#"[{"a":"1","b":2},{"b":3,"c":true}]"#).unwrap();
        let (header, rows) = read_json_table(&path).unwrap();
        assert_eq!(header, ["a", "b", "c"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 3);
        assert_eq!(
            rows[1][header.iter().position(|key| key == "b").unwrap()],
            "3"
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn render_json_honors_indent() {
        let value = serde_json::json!([{"a": 1}]);
        let text = render_json(&value, 4).unwrap();
        assert!(text.contains("\n    {"));
        assert!(text.contains("\n        \"a\""));
    }

    #[test]
    fn table_to_json_keeps_header_order() {
        let header = vec!["name".to_string(), "age".to_string()];
        let rows = vec![vec!["Alice".to_string(), "30".to_string()]];
        let value = table_to_json(&header, &rows);
        let text = render_json(&value, 0).unwrap();
        assert!(text.find("\"name\"").unwrap() < text.find("\"age\"").unwrap());
    }

    #[test]
    fn write_table_preserves_existing_crlf() {
        let dir = std::env::temp_dir().join(format!("fcmd-csv-crlf-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.csv");
        fs::write(&path, b"a,b\r\n1,2\r\n").unwrap();
        write_table(
            &path,
            Some(&["a".to_string(), "b".to_string()]),
            &[vec!["3".to_string(), "4".to_string()]],
        )
        .expect("写 CSV");
        assert_eq!(fs::read(&path).unwrap(), b"a,b\r\n3,4\r\n");
        let _ = fs::remove_dir_all(&dir);
    }
}
