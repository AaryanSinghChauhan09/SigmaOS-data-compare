//! CLI-level tests for sigmaos-data-compare (AAA).

use std::fs;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_sigmaos-data-compare")
}

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("dcmp-{tag}-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn help_and_version() {
    assert!(Command::new(bin())
        .arg("--help")
        .output()
        .unwrap()
        .status
        .success());
    assert!(Command::new(bin())
        .arg("--version")
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn identical_csv_exit_zero() {
    let d = tmpdir("same");
    fs::write(d.join("a.csv"), "h1,h2\n1,x\n").unwrap();
    fs::write(d.join("b.csv"), "h1,h2\n1,x\n").unwrap();
    let out = Command::new(bin())
        .args([
            d.join("a.csv").to_str().unwrap(),
            d.join("b.csv").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("identical"));
}

#[test]
fn csv_diff_exit_one() {
    let d = tmpdir("csv");
    fs::write(d.join("a.csv"), "id,v\n1,a\n2,b\n").unwrap();
    fs::write(d.join("b.csv"), "id,v\n1,a\n2,Z\n3,c\n").unwrap();
    let out = Command::new(bin())
        .args([
            "-k",
            "id",
            d.join("a.csv").to_str().unwrap(),
            d.join("b.csv").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("changed") || s.contains("~"), "got: {s}");
    assert!(s.contains("added") || s.contains("+"), "got: {s}");
}

#[test]
fn json_diff_exit_one() {
    let d = tmpdir("json");
    fs::write(d.join("a.json"), r#"{"a":1,"b":2}"#).unwrap();
    fs::write(d.join("b.json"), r#"{"a":1,"b":3,"c":4}"#).unwrap();
    let out = Command::new(bin())
        .args([
            d.join("a.json").to_str().unwrap(),
            d.join("b.json").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("$.b") && s.contains("$.c"), "got: {s}");
}

#[test]
fn json_report_valid() {
    let d = tmpdir("jsonout");
    fs::write(d.join("a.json"), r#"{"x":1}"#).unwrap();
    fs::write(d.join("b.json"), r#"{"x":2}"#).unwrap();
    let out = Command::new(bin())
        .args([
            "--json",
            d.join("a.json").to_str().unwrap(),
            d.join("b.json").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["format"], "json");
    assert!(!v["diffs"].as_array().unwrap().is_empty());
}

#[test]
fn missing_file_exit_two() {
    let out = Command::new(bin())
        .args(["/nope1", "/nope2"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn bad_json_exit_two() {
    let d = tmpdir("bad");
    fs::write(d.join("a.json"), "{not json").unwrap();
    fs::write(d.join("b.json"), "{}").unwrap();
    let out = Command::new(bin())
        .args([
            d.join("a.json").to_str().unwrap(),
            d.join("b.json").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
