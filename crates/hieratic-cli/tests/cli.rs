//! The command line program, run as a user would run it.

use std::io::Write;
use std::process::{Command, Stdio};

fn hieratic() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hieratic"))
}

fn run(args: &[&str], input: &[u8]) -> (i32, Vec<u8>, String) {
    let mut child = hieratic()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The program may stop reading early; a closed pipe is not a failure.
    let _ = child.stdin.take().unwrap().write_all(input);
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap(),
        out.stdout,
        String::from_utf8(out.stderr).unwrap(),
    )
}

const GOOD: &[u8] = br#"{"hieratic": 1, "content": ["Hello"]}"#;
const BAD: &[u8] = br#"{"hieratic": 1, "content": [{"type": "hedaing", "text": "x"}]}"#;

#[test]
fn render_writes_a_zip_to_standard_output() {
    let (code, out, err) = run(&["render", "-", "-o", "-"], GOOD);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with(b"PK\x03\x04"));
}

#[test]
fn render_writes_a_file() {
    let dir = std::env::temp_dir().join(format!("hieratic-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("in.json");
    let output = dir.join("out.docx");
    std::fs::write(&input, GOOD).unwrap();
    let (code, _, err) = run(
        &[
            "render",
            input.to_str().unwrap(),
            "-o",
            output.to_str().unwrap(),
        ],
        b"",
    );
    assert_eq!(code, 0, "{err}");
    assert!(std::fs::read(&output).unwrap().starts_with(b"PK"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn problems_end_with_status_one_and_write_nothing() {
    let (code, out, err) = run(&["render", "-", "-o", "-"], BAD);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(err.contains("/content/0"), "{err}");
    assert!(
        err.contains("heading"),
        "the hint names the right word: {err}"
    );
}

#[test]
fn check_reports_problems_as_json() {
    let (code, out, _) = run(&["check", "-", "--json"], BAD);
    assert_eq!(code, 1);
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let text = v.to_string();
    assert!(text.contains("/content/0"), "{text}");
    let (code, _, _) = run(&["check", "-"], GOOD);
    assert_eq!(code, 0);
}

#[test]
fn broken_json_names_line_and_column() {
    let (code, _, err) = run(&["check", "-"], b"{\"hieratic\": 1,\n \"content\": [}");
    assert_eq!(code, 1);
    assert!(err.contains("line 2"), "{err}");
}

#[test]
fn schema_is_json() {
    let (code, out, _) = run(&["schema"], b"");
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert!(v["$defs"].is_object());
}

#[test]
fn wrong_usage_ends_with_status_two() {
    for args in [
        &["render", "-"][..],
        &["frobnicate"],
        &["render", "/nonexistent/in.json", "-o", "-"],
        &["check", "-", "--nope"],
    ] {
        let (code, _, err) = run(args, GOOD);
        assert_eq!(code, 2, "{args:?}: {err}");
        assert!(!err.is_empty());
    }
    let (code, out, _) = run(&["--help"], b"");
    assert_eq!(code, 0);
    assert!(String::from_utf8(out).unwrap().contains("Usage:"));
}
