//! data-compare — structured data comparison engine for SigmaOS.
//!
//! Compares CSV and JSON documents semantically: CSV rows compared as
//! records (keyed or positional), JSON compared structurally with
//! path-addressed differences. Reports added/removed/changed entries
//! rather than line-level hunks (that is `SigmaOS-data-diff`'s job).
//!
//! Inspired by `csvcut`/`daff`/`json-diff` conventions; clean-room Rust.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

/// Comparison errors.
#[derive(Debug, thiserror::Error)]
pub enum CompareError {
    /// I/O failure.
    #[error("io: {0}")]
    Io(#[from] io::Error),
    /// Parse failure with context.
    #[error("{kind} parse error: {msg}")]
    Parse { kind: &'static str, msg: String },
    /// Unsupported input format.
    #[error("unsupported format: {0}")]
    Unsupported(String),
}

/// Detected input format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// CSV with header row.
    Csv,
    /// JSON document.
    Json,
}

/// Detect format from file extension, falling back to content sniff.
pub fn detect_format(path: &Path, bytes: &[u8]) -> Format {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "csv" | "tsv" => return Format::Csv,
        "json" | "jsonl" | "ndjson" => return Format::Json,
        _ => {}
    }
    let trimmed: &[u8] = {
        let mut i = 0;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        &bytes[i..]
    };
    if trimmed.first() == Some(&b'{') || trimmed.first() == Some(&b'[') {
        Format::Json
    } else {
        Format::Csv
    }
}

// ---------- CSV ----------

/// A parsed CSV table: header + rows of string cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvTable {
    /// Header names (may contain duplicates — keyed ops use first).
    pub header: Vec<String>,
    /// Data rows.
    pub rows: Vec<Vec<String>>,
}

/// Parse CSV text (RFC 4180 subset: quoted fields, `""` escape,
/// commas/newlines inside quotes). No multiline-record streaming —
/// whole input in memory.
pub fn parse_csv(text: &str) -> Result<CsvTable, CompareError> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut field = String::new();
    let mut record: Vec<String> = Vec::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    let mut field_started = false;

    while let Some(c) = chars.next() {
        if in_quotes {
            match c {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                    }
                }
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if !field_started => {
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                record.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\n' | '\r' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                record.push(std::mem::take(&mut field));
                field_started = false;
                // skip completely empty trailing record
                if !(record.len() == 1 && record[0].is_empty() && field.is_empty()) {
                    rows.push(std::mem::take(&mut record));
                } else {
                    record.clear();
                }
            }
            _ => {
                field.push(c);
                field_started = true;
            }
        }
    }
    // final field/record
    if field_started || !field.is_empty() || !record.is_empty() {
        record.push(field);
        rows.push(record);
    }
    if rows.is_empty() {
        return Ok(CsvTable {
            header: Vec::new(),
            rows: Vec::new(),
        });
    }
    let header = rows.remove(0);
    Ok(CsvTable { header, rows })
}

/// Serialize a CsvTable back to CSV text.
pub fn write_csv(t: &CsvTable) -> String {
    let mut out = String::new();
    let esc = |s: &str| -> String {
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    out.push_str(
        &t.header
            .iter()
            .map(|h| esc(h))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push('\n');
    for r in &t.rows {
        out.push_str(&r.iter().map(|c| esc(c)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

// ---------- JSON ----------

/// Minimal JSON value for comparison (ordered keys preserved via
/// Vec — duplicate keys are significant).
#[derive(Debug, Clone, PartialEq)]
pub enum JVal {
    /// null
    Null,
    /// true/false
    Bool(bool),
    /// number (raw text preserved for exactness)
    Num(String),
    /// string
    Str(String),
    /// array
    Arr(Vec<JVal>),
    /// object: Vec of (key, value) pairs
    Obj(Vec<(String, JVal)>),
}

/// Parse JSON text into JVal.
pub fn parse_json(text: &str) -> Result<JVal, CompareError> {
    let mut p = JsonParser {
        b: text.as_bytes(),
        i: 0,
    };
    p.ws();
    let v = p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return Err(CompareError::Parse {
            kind: "json",
            msg: format!("trailing data at byte {}", p.i),
        });
    }
    Ok(v)
}

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }
    fn err(&self, msg: &str) -> CompareError {
        CompareError::Parse {
            kind: "json",
            msg: format!("{msg} at byte {}", self.i),
        }
    }
    fn value(&mut self) -> Result<JVal, CompareError> {
        self.ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(JVal::Str(self.string()?)),
            Some(b't') => self.lit("true", JVal::Bool(true)),
            Some(b'f') => self.lit("false", JVal::Bool(false)),
            Some(b'n') => self.lit("null", JVal::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            _ => Err(self.err("expected value")),
        }
    }
    fn lit(&mut self, s: &str, v: JVal) -> Result<JVal, CompareError> {
        if self.b[self.i..].starts_with(s.as_bytes()) {
            self.i += s.len();
            Ok(v)
        } else {
            Err(self.err("bad literal"))
        }
    }
    fn number(&mut self) -> Result<JVal, CompareError> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-') {
                self.i += 1;
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.b[start..self.i])
            .map_err(|_| self.err("bad utf8 in number"))?;
        // validate loosely: must parse as f64
        if s.parse::<f64>().is_err() {
            return Err(self.err("invalid number"));
        }
        Ok(JVal::Num(s.to_string()))
    }
    fn string(&mut self) -> Result<String, CompareError> {
        if self.peek() != Some(b'"') {
            return Err(self.err("expected string"));
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err(self.err("unterminated string")),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let e = self.peek().ok_or_else(|| self.err("bad escape"))?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            if self.i + 4 > self.b.len() {
                                return Err(self.err("short unicode escape"));
                            }
                            let hex = std::str::from_utf8(&self.b[self.i..self.i + 4])
                                .map_err(|_| self.err("bad unicode escape"))?;
                            let cp = u32::from_str_radix(hex, 16)
                                .map_err(|_| self.err("bad unicode escape"))?;
                            self.i += 4;
                            // surrogate pair
                            if (0xD800..0xDC00).contains(&cp)
                                && self.b[self.i..].starts_with(b"\\u")
                            {
                                let h2 = std::str::from_utf8(&self.b[self.i + 2..self.i + 6])
                                    .unwrap_or("");
                                if let Ok(lo) = u32::from_str_radix(h2, 16) {
                                    if (0xDC00..0xE000).contains(&lo) {
                                        self.i += 6;
                                        let c = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                        out.push(char::from_u32(c).unwrap_or('\u{fffd}'));
                                        continue;
                                    }
                                }
                            }
                            out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err(self.err("bad escape")),
                    }
                }
                Some(c) if c < 0x20 => return Err(self.err("raw control char")),
                _ => {
                    // collect UTF-8 sequence
                    let start = self.i;
                    self.i += 1;
                    while self.i < self.b.len() && (self.b[self.i] & 0xC0) == 0x80 {
                        self.i += 1;
                    }
                    let s = std::str::from_utf8(&self.b[start..self.i])
                        .map_err(|_| self.err("bad utf8"))?;
                    out.push_str(s);
                }
            }
        }
    }
    fn array(&mut self) -> Result<JVal, CompareError> {
        self.i += 1; // [
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(JVal::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                }
                Some(b']') => {
                    self.i += 1;
                    return Ok(JVal::Arr(items));
                }
                _ => return Err(self.err("expected , or ]")),
            }
        }
    }
    fn object(&mut self) -> Result<JVal, CompareError> {
        self.i += 1; // {
        let mut pairs = Vec::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(JVal::Obj(pairs));
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expected object key"));
            }
            let key = self.string()?;
            self.ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected :"));
            }
            self.i += 1;
            let val = self.value()?;
            pairs.push((key, val));
            self.ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                }
                Some(b'}') => {
                    self.i += 1;
                    return Ok(JVal::Obj(pairs));
                }
                _ => return Err(self.err("expected , or }")),
            }
        }
    }
}

// ---------- Comparison ----------

/// One reported difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diff {
    /// CSV row present only in old (matched by key or position).
    CsvRemoved { row: usize, record: Vec<String> },
    /// CSV row present only in new.
    CsvAdded { row: usize, record: Vec<String> },
    /// CSV row matched but cells differ.
    CsvChanged {
        row: usize,
        column: String,
        old: String,
        new: String,
    },
    /// JSON value at path only in old / different.
    JsonDiff {
        path: String,
        old: Option<String>,
        new: Option<String>,
    },
}

/// Result of a comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Format compared.
    pub format: Format,
    /// All differences found.
    pub diffs: Vec<Diff>,
}

impl Report {
    /// True when no differences.
    pub fn is_identical(&self) -> bool {
        self.diffs.is_empty()
    }
}

/// Compare two CSV texts. `key` selects a header column used to match
/// rows; `None` matches positionally.
pub fn compare_csv(old: &CsvTable, new: &CsvTable, key: Option<&str>) -> Report {
    let mut diffs = Vec::new();
    let key_idx = key.and_then(|k| old.header.iter().position(|h| h == k));
    let new_key_idx = key.and_then(|k| new.header.iter().position(|h| h == k));

    if key.is_some() && (key_idx.is_none() || new_key_idx.is_none()) {
        diffs.push(Diff::CsvChanged {
            row: 0,
            column: "<header>".into(),
            old: format!("key {:?} missing", key),
            new: String::new(),
        });
        return Report {
            format: Format::Csv,
            diffs,
        };
    }

    // Build key→row maps or positional lists.
    if let (Some(ki), Some(nki)) = (key_idx, new_key_idx) {
        let mut old_map: BTreeMap<String, (usize, &Vec<String>)> = BTreeMap::new();
        for (i, r) in old.rows.iter().enumerate() {
            let k = r.get(ki).cloned().unwrap_or_default();
            old_map.insert(k, (i + 2, r)); // +2: header is row 1
        }
        let mut seen = std::collections::HashSet::new();
        for (j, r) in new.rows.iter().enumerate() {
            let k = r.get(nki).cloned().unwrap_or_default();
            seen.insert(k.clone());
            match old_map.get(&k) {
                None => diffs.push(Diff::CsvAdded {
                    row: j + 2,
                    record: r.clone(),
                }),
                Some(&(oi, orow)) => {
                    // compare shared columns by header name
                    for (ci, h) in old.header.iter().enumerate() {
                        let nv = match new.header.iter().position(|x| x == h) {
                            Some(nh) => r.get(nh).cloned().unwrap_or_default(),
                            None => continue,
                        };
                        let ov = orow.get(ci).cloned().unwrap_or_default();
                        if ov != nv {
                            diffs.push(Diff::CsvChanged {
                                row: oi,
                                column: h.clone(),
                                old: ov,
                                new: nv,
                            });
                        }
                    }
                }
            }
        }
        for (k, (oi, orow)) in &old_map {
            if !seen.contains(k) {
                diffs.push(Diff::CsvRemoved {
                    row: *oi,
                    record: (*orow).clone(),
                });
            }
        }
        diffs.sort_by_key(|d| match d {
            Diff::CsvRemoved { row, .. }
            | Diff::CsvAdded { row, .. }
            | Diff::CsvChanged { row, .. } => *row,
            _ => 0,
        });
    } else {
        // positional compare
        let max = old.rows.len().max(new.rows.len());
        for i in 0..max {
            match (old.rows.get(i), new.rows.get(i)) {
                (Some(a), Some(b)) => {
                    let cols = a.len().max(b.len());
                    for c in 0..cols {
                        let av = a.get(c).cloned().unwrap_or_default();
                        let bv = b.get(c).cloned().unwrap_or_default();
                        if av != bv {
                            diffs.push(Diff::CsvChanged {
                                row: i + 2,
                                column: old
                                    .header
                                    .get(c)
                                    .cloned()
                                    .unwrap_or_else(|| format!("col{}", c + 1)),
                                old: av,
                                new: bv,
                            });
                        }
                    }
                }
                (Some(a), None) => {
                    diffs.push(Diff::CsvRemoved {
                        row: i + 2,
                        record: a.clone(),
                    });
                }
                (None, Some(b)) => {
                    diffs.push(Diff::CsvAdded {
                        row: i + 2,
                        record: b.clone(),
                    });
                }
                (None, None) => {}
            }
        }
    }
    Report {
        format: Format::Csv,
        diffs,
    }
}

/// Compare two JSON values recursively, emitting path-addressed diffs.
pub fn compare_json(old: &JVal, new: &JVal) -> Vec<Diff> {
    let mut out = Vec::new();
    json_diff(old, new, "$".to_string(), &mut out);
    out
}

fn json_diff(old: &JVal, new: &JVal, path: String, out: &mut Vec<Diff>) {
    match (old, new) {
        (JVal::Obj(a), JVal::Obj(b)) => {
            // union of keys in order: old keys then new-only keys
            let mut keys: Vec<String> = Vec::new();
            for (k, _) in a {
                if !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
            for (k, _) in b {
                if !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
            for k in keys {
                let av = a.iter().find(|(kk, _)| *kk == k).map(|(_, v)| v);
                let bv = b.iter().find(|(kk, _)| *kk == k).map(|(_, v)| v);
                let p = format!("{path}.{k}");
                match (av, bv) {
                    (Some(x), Some(y)) => json_diff(x, y, p, out),
                    (Some(x), None) => out.push(Diff::JsonDiff {
                        path: p,
                        old: Some(jval_brief(x)),
                        new: None,
                    }),
                    (None, Some(y)) => out.push(Diff::JsonDiff {
                        path: p,
                        old: None,
                        new: Some(jval_brief(y)),
                    }),
                    (None, None) => {}
                }
            }
        }
        (JVal::Arr(a), JVal::Arr(b)) => {
            let max = a.len().max(b.len());
            for i in 0..max {
                let p = format!("{path}[{i}]");
                match (a.get(i), b.get(i)) {
                    (Some(x), Some(y)) => json_diff(x, y, p, out),
                    (Some(x), None) => out.push(Diff::JsonDiff {
                        path: p,
                        old: Some(jval_brief(x)),
                        new: None,
                    }),
                    (None, Some(y)) => out.push(Diff::JsonDiff {
                        path: p,
                        old: None,
                        new: Some(jval_brief(y)),
                    }),
                    (None, None) => {}
                }
            }
        }
        _ => {
            if old != new {
                out.push(Diff::JsonDiff {
                    path,
                    old: Some(jval_brief(old)),
                    new: Some(jval_brief(new)),
                });
            }
        }
    }
}

/// Compact rendering of a JVal for diff reports.
pub fn jval_brief(v: &JVal) -> String {
    match v {
        JVal::Null => "null".into(),
        JVal::Bool(b) => b.to_string(),
        JVal::Num(n) => n.clone(),
        JVal::Str(s) => format!("\"{s}\""),
        JVal::Arr(a) => format!("[{} items]", a.len()),
        JVal::Obj(o) => format!("{{{} keys}}", o.len()),
    }
}

/// Load + compare two files end-to-end.
pub fn compare_files(
    old_path: &Path,
    new_path: &Path,
    csv_key: Option<&str>,
) -> Result<Report, CompareError> {
    let ob = fs::read(old_path)?;
    let nb = fs::read(new_path)?;
    let fmt = detect_format(old_path, &ob);
    match fmt {
        Format::Csv => {
            let ot = String::from_utf8(ob).map_err(|_| CompareError::Parse {
                kind: "csv",
                msg: "not utf-8".into(),
            })?;
            let nt = String::from_utf8(nb).map_err(|_| CompareError::Parse {
                kind: "csv",
                msg: "not utf-8".into(),
            })?;
            let oc = parse_csv(&ot)?;
            let nc = parse_csv(&nt)?;
            Ok(compare_csv(&oc, &nc, csv_key))
        }
        Format::Json => {
            let ot = String::from_utf8(ob).map_err(|_| CompareError::Parse {
                kind: "json",
                msg: "not utf-8".into(),
            })?;
            let nt = String::from_utf8(nb).map_err(|_| CompareError::Parse {
                kind: "json",
                msg: "not utf-8".into(),
            })?;
            let oj = parse_json(&ot)?;
            let nj = parse_json(&nt)?;
            let diffs = compare_json(&oj, &nj);
            Ok(Report {
                format: Format::Json,
                diffs,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_parse_basic() {
        let t = parse_csv("a,b\n1,2\n3,4\n").unwrap();
        assert_eq!(t.header, vec!["a", "b"]);
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0], vec!["1", "2"]);
    }

    #[test]
    fn csv_parse_quotes() {
        let t = parse_csv("a,b\n\"x,y\",\"he said \"\"hi\"\"\"\n").unwrap();
        assert_eq!(t.rows[0][0], "x,y");
        assert_eq!(t.rows[0][1], "he said \"hi\"");
    }

    #[test]
    fn csv_roundtrip() {
        let t = parse_csv("a,b\n\"x,y\",2\n").unwrap();
        let s = write_csv(&t);
        let t2 = parse_csv(&s).unwrap();
        assert_eq!(t, t2);
    }

    #[test]
    fn csv_positional_diff() {
        let a = parse_csv("h1,h2\n1,x\n2,y\n").unwrap();
        let b = parse_csv("h1,h2\n1,x\n2,Z\n3,w\n").unwrap();
        let r = compare_csv(&a, &b, None);
        assert!(!r.is_identical());
        assert!(r.diffs.iter().any(|d| matches!(d, Diff::CsvChanged { .. })));
        assert!(r.diffs.iter().any(|d| matches!(d, Diff::CsvAdded { .. })));
    }

    #[test]
    fn csv_keyed_diff() {
        let a = parse_csv("id,name,v\n1,a,1.0\n2,b,2.0\n").unwrap();
        let b = parse_csv("id,name,v\n2,b,9.9\n3,c,3.0\n").unwrap();
        let r = compare_csv(&a, &b, Some("id"));
        assert!(r.diffs.iter().any(|d| matches!(d, Diff::CsvRemoved { .. })));
        assert!(r.diffs.iter().any(|d| matches!(d, Diff::CsvAdded { .. })));
        assert!(r
            .diffs
            .iter()
            .any(|d| matches!(d, Diff::CsvChanged { column, .. } if column == "v")));
    }

    #[test]
    fn json_parse_nested() {
        let v = parse_json(r#"{"a":[1,{"b":"x"}],"c":null}"#).unwrap();
        match v {
            JVal::Obj(p) => assert_eq!(p.len(), 2),
            _ => panic!("not obj"),
        }
    }

    #[test]
    fn json_diff_paths() {
        let a = parse_json(r#"{"a":1,"b":{"c":2}}"#).unwrap();
        let b = parse_json(r#"{"a":1,"b":{"c":3},"d":4}"#).unwrap();
        let d = compare_json(&a, &b);
        assert_eq!(d.len(), 2);
        assert!(d
            .iter()
            .any(|x| matches!(x, Diff::JsonDiff { path, .. } if path == "$.b.c")));
        assert!(d
            .iter()
            .any(|x| matches!(x, Diff::JsonDiff { path, .. } if path == "$.d")));
    }

    #[test]
    fn json_identical() {
        let a = parse_json(r#"{"x":[1,2]}"#).unwrap();
        let b = parse_json(r#"{"x":[1,2]}"#).unwrap();
        assert!(compare_json(&a, &b).is_empty());
    }

    #[test]
    fn detect_by_ext() {
        assert_eq!(detect_format(Path::new("a.csv"), b"x"), Format::Csv);
        assert_eq!(detect_format(Path::new("a.json"), b"x"), Format::Json);
        assert_eq!(detect_format(Path::new("a"), b"{\"k\":1}"), Format::Json);
        assert_eq!(detect_format(Path::new("a"), b"h1,h2\n1,2"), Format::Csv);
    }

    #[test]
    fn json_string_escapes() {
        let v = parse_json(r#""a\nb\u0041""#).unwrap();
        assert_eq!(v, JVal::Str("a\nbA".into()));
    }

    #[test]
    fn json_surrogate_pair() {
        let v = parse_json(r#""\uD83D\uDE00""#).unwrap();
        assert_eq!(v, JVal::Str("😀".into()));
    }
}
