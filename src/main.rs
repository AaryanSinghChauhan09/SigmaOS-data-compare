//! sigmaos-data-compare — structured data comparison CLI.

#![forbid(unsafe_code)]

use sigmaos_data_compare_lib as dc;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
sigmaos-data-compare — compare structured data files (CSV / JSON)

Usage: sigmaos-data-compare [OPTIONS] FILE1 FILE2

Options:
  -k, --key COLUMN    CSV: match rows by this header column
                      (default: positional row compare)
      --json          force JSON output of the report
      --brief         only report identical/differ
      --help          show this help
      --version       print version

Format is auto-detected from extension (.csv/.tsv/.json) or content.
Exit status: 0 = identical, 1 = differences found, 2 = error.
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut key: Option<String> = None;
    let mut json_out = false;
    let mut brief = false;
    let mut files: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "--help" | "-h" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--version" => {
                println!("sigmaos-data-compare {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "-k" | "--key" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("sigmaos-data-compare: -k requires a column");
                    return ExitCode::from(2);
                };
                key = Some(v.clone());
            }
            "--json" => json_out = true,
            "--brief" | "-q" => brief = true,
            _ if a.starts_with('-') && a != "-" => {
                eprintln!("sigmaos-data-compare: unknown option: {a}");
                return ExitCode::from(2);
            }
            _ => files.push(a.clone()),
        }
        i += 1;
    }

    if files.len() != 2 {
        eprintln!("sigmaos-data-compare: exactly two files required");
        return ExitCode::from(2);
    }

    let report = match dc::compare_files(
        &PathBuf::from(&files[0]),
        &PathBuf::from(&files[1]),
        key.as_deref(),
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("sigmaos-data-compare: {e}");
            return ExitCode::from(2);
        }
    };

    if brief {
        if report.is_identical() {
            println!("identical");
        } else {
            println!("{} difference(s)", report.diffs.len());
        }
    } else if json_out {
        print!("{}", render_json(&report));
    } else {
        print!("{}", render_text(&report));
    }

    if report.is_identical() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn render_text(r: &dc::Report) -> String {
    if r.is_identical() {
        return "identical\n".to_string();
    }
    let mut out = String::new();
    for d in &r.diffs {
        match d {
            dc::Diff::CsvRemoved { row, record } => {
                out.push_str(&format!("- row {row}: {}\n", record.join(", ")));
            }
            dc::Diff::CsvAdded { row, record } => {
                out.push_str(&format!("+ row {row}: {}\n", record.join(", ")));
            }
            dc::Diff::CsvChanged {
                row,
                column,
                old,
                new,
            } => {
                out.push_str(&format!("~ row {row} col {column}: {old:?} -> {new:?}\n"));
            }
            dc::Diff::JsonDiff { path, old, new } => match (old, new) {
                (Some(o), Some(n)) => {
                    out.push_str(&format!("~ {path}: {o} -> {n}\n"));
                }
                (Some(o), None) => out.push_str(&format!("- {path}: {o}\n")),
                (None, Some(n)) => out.push_str(&format!("+ {path}: {n}\n")),
                (None, None) => {}
            },
        }
    }
    out
}

fn render_json(r: &dc::Report) -> String {
    let mut s = String::from("{\"format\":\"");
    s.push_str(match r.format {
        dc::Format::Csv => "csv",
        dc::Format::Json => "json",
    });
    s.push_str("\",\"diffs\":[");
    for (i, d) in r.diffs.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        match d {
            dc::Diff::CsvRemoved { row, record } => {
                s.push_str(&format!(
                    "{{\"type\":\"removed\",\"row\":{row},\"record\":{}}}",
                    json_arr(record)
                ));
            }
            dc::Diff::CsvAdded { row, record } => {
                s.push_str(&format!(
                    "{{\"type\":\"added\",\"row\":{row},\"record\":{}}}",
                    json_arr(record)
                ));
            }
            dc::Diff::CsvChanged {
                row,
                column,
                old,
                new,
            } => {
                s.push_str(&format!(
                    "{{\"type\":\"changed\",\"row\":{row},\"column\":{},\"old\":{},\"new\":{}}}",
                    json_str(column),
                    json_str(old),
                    json_str(new)
                ));
            }
            dc::Diff::JsonDiff { path, old, new } => {
                s.push_str(&format!(
                    "{{\"type\":\"json\",\"path\":{},\"old\":{},\"new\":{}}}",
                    json_str(path),
                    opt_str(old.as_deref()),
                    opt_str(new.as_deref())
                ));
            }
        }
    }
    s.push_str("]}\n");
    s
}

fn opt_str(v: Option<&str>) -> String {
    match v {
        Some(s) => json_str(s),
        None => "null".into(),
    }
}

fn json_arr(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| json_str(s)).collect();
    format!("[{}]", inner.join(","))
}

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
