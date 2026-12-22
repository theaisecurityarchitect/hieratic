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

#[test]
fn a_reader_that_goes_away_is_no_crash() {
    for args in [&["schema"][..], &["--help"], &["check", "-", "--json"]] {
        let mut child = hieratic()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Nobody reads what the program writes.
        drop(child.stdout.take());
        let _ = child.stdin.take().unwrap().write_all(BAD);
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_ne!(out.status.code(), Some(101), "{args:?}: {err}");
        assert!(!err.contains("panicked"), "{args:?}: {err}");
    }
}

#[test]
fn the_report_does_not_mix_with_the_document() {
    let (code, out, err) = run(&["render", "-", "-o", "-", "--json"], GOOD);
    assert_eq!(code, 0, "{err}");
    // The archive ends with its end record: nothing follows it.
    let end = out.len() - 22;
    assert_eq!(&out[end..end + 4], b"PK\x05\x06");
    let report: serde_json::Value = serde_json::from_str(&err).unwrap();
    assert_eq!(report["ok"], true);
    let (code, out, err) = run(&["render", "-", "-o", "-", "--json"], BAD);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    let report: serde_json::Value = serde_json::from_str(&err).unwrap();
    assert_eq!(report["ok"], false);
}

#[test]
fn the_input_is_never_overwritten_and_files_are_whole() {
    let dir = std::env::temp_dir().join(format!("hieratic-cli-b-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("in.json");
    std::fs::write(&input, GOOD).unwrap();
    let path = input.to_str().unwrap();
    let (code, _, err) = run(&["render", path, "-o", path], b"");
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("is the input"), "{err}");
    assert_eq!(std::fs::read(&input).unwrap(), GOOD);
    // A document with problems leaves an older output alone.
    let output = dir.join("out.docx");
    std::fs::write(&output, b"old").unwrap();
    let bad = dir.join("bad.json");
    std::fs::write(&bad, BAD).unwrap();
    let (code, _, _) = run(
        &[
            "render",
            bad.to_str().unwrap(),
            "-o",
            output.to_str().unwrap(),
        ],
        b"",
    );
    assert_eq!(code, 1);
    assert_eq!(std::fs::read(&output).unwrap(), b"old");
    // A good one replaces it, and no helper file stays behind.
    let (code, _, err) = run(&["render", path, "-o", output.to_str().unwrap()], b"");
    assert_eq!(code, 0, "{err}");
    assert!(std::fs::read(&output).unwrap().starts_with(b"PK"));
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(names.iter().all(|n| !n.ends_with(".part")), "{names:?}");
    // A folder that is not there: an error, and status two.
    let (code, _, _) = run(
        &[
            "render",
            path,
            "-o",
            dir.join("no/such/out.docx").to_str().unwrap(),
        ],
        b"",
    );
    assert_eq!(code, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn names_that_start_with_a_dash() {
    let dir = std::env::temp_dir().join(format!("hieratic-cli-c-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("-in.json"), GOOD).unwrap();
    let out = hieratic()
        .current_dir(&dir)
        .args(["check", "--", "-in.json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pictures_are_handed_over_by_name() {
    let dir = std::env::temp_dir().join(format!("hieratic-cli-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("bar.png");
    std::fs::write(&png, hieratic::picture::solid_png(8, 4, [0, 0, 0, 255])).unwrap();
    let png = png.to_str().unwrap();
    let doc = br#"{"hieratic": 1, "content": [{"type": "image", "src": "bar.png"}, {"type": "image", "src": "logo"}]}"#;
    // Under its file name, and under a name of its own.
    let logo = format!("logo={png}");
    let (code, out, err) = run(
        &["render", "-", "-o", "-", "--file", png, "--file", &logo],
        doc,
    );
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with(b"PK"));
    let (code, _, err) = run(&["check", "-", "--file", png, "--file", &logo], doc);
    assert_eq!((code, err.trim()), (0, "ok"));
    // A picture that was not handed over is a problem of the document.
    let (code, out, err) = run(&["render", "-", "-o", "-", "--file", png], doc);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(err.contains("no file named \"logo\""), "{err}");
    let (_, _, err) = run(&["check", "-"], doc);
    assert!(err.contains("under this name, with --file"), "{err}");
    // A file that is not there is wrong usage.
    let (code, _, err) = run(
        &["render", "-", "-o", "-", "--file", "/nonexistent/x.png"],
        doc,
    );
    assert_eq!(code, 2);
    assert!(err.contains("cannot read /nonexistent/x.png"), "{err}");
    let (code, _, _) = run(&["render", "-", "-o", "-", "--file"], doc);
    assert_eq!(code, 2);
    // A name without a path says what is missing.
    let (code, _, err) = run(&["render", "-", "-o", "-", "--file", "logo="], doc);
    assert_eq!(code, 2);
    assert!(err.contains("no path follows"), "{err}");
    // The option and its value in one word.
    let joined = format!("--file=logo={png}");
    let whole = format!("--file={png}");
    let (code, out, err) = run(&["render", "-", "--output=-", &whole, &joined], doc);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with(b"PK"));
    let (code, _, err) = run(&["render", "-", "-o", "-", "--file="], doc);
    assert_eq!(code, 2);
    assert!(err.contains("--file needs a file name"), "{err}");
    // A name with a "/" in it is no name; the path it would make is not there.
    let wrong = format!("img/logo={png}");
    let (code, _, err) = run(&["render", "-", "-o", "-", "--file", &wrong], doc);
    assert_eq!(code, 2);
    assert!(err.contains("a name has no \"/\" in it"), "{err}");
    // A name that is too long, and too many names, are told apart.
    let long = format!("{}={png}", "n".repeat(300));
    let (code, _, err) = run(&["render", "-", "-o", "-", "--file", &long], doc);
    assert_eq!(code, 2);
    assert!(err.contains("more than 255 bytes"), "{err}");
    // A file whose own name has a "=" is taken whole.
    std::fs::write(
        dir.join("a=b.png"),
        hieratic::picture::solid_png(8, 4, [0, 0, 0, 255]),
    )
    .unwrap();
    let input = dir.join("in.json");
    std::fs::write(
        &input,
        br#"{"hieratic": 1, "content": [{"type": "image", "src": "a=b.png"}]}"#,
    )
    .unwrap();
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_hieratic"))
        .args(["check", "in.json", "--file", "a=b.png"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_form_is_written_and_then_changed() {
    let dir = std::env::temp_dir().join(format!("hieratic-cli-edit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let form = dir.join("form.docx");
    let form_path = form.to_str().unwrap();
    let (code, _, err) = run(
        &["render", "-", "-o", form_path],
        br#"{"hieratic": 1, "content": ["Dear {{name}},", {"type": "list", "items": ["{{#each things as t}}{{t.what}}: {{ t.price | number:2 }}{{/each}}"]}, "Kind regards"]}"#,
    );
    assert_eq!(code, 0, "{err}");
    let job = br#"{"hieratic": 1, "edit": "form.docx", "data": {"name": "Ada", "things": [{"what": "Tea", "price": 9}]},
        "changes": [{"fill": true}, {"replace": {"Kind regards": "Yours"}}]}"#;
    let (code, out, err) = run(&["render", "-", "-o", "-", "--file", form_path], job);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with(b"PK"));
    let (code, _, err) = run(&["check", "-", "--file", form_path], job);
    assert_eq!((code, err.trim()), (0, "ok"));
    // A value the form asks for and the data lacks is a problem of the
    // request, told with its place.
    let bare = br#"{"hieratic": 1, "edit": "form.docx", "changes": [{"fill": true}]}"#;
    let (code, out, err) = run(&["render", "-", "-o", "-", "--file", form_path], bare);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(
        err.contains("/changes/0/fill") && err.contains("name"),
        "{err}"
    );
    // The data can come from a file, and a list from a table.
    let data = dir.join("data.json");
    std::fs::write(&data, br#"{"name": "Bob"}"#).unwrap();
    let table = dir.join("things.csv");
    std::fs::write(&table, "what;price\nCups;43,5\nTea;9\n").unwrap();
    let csv = format!("things={}", table.to_str().unwrap());
    let with_data = [
        "render",
        "-",
        "-o",
        "-",
        "--file",
        form_path,
        "--data",
        data.to_str().unwrap(),
        "--csv",
        &csv,
        "--decimal",
        ",",
    ];
    let (code, out, err) = run(&with_data, bare);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with(b"PK"));
    // The same data in a document of its own; expand shows it filled in.
    let doc = br#"{"hieratic": 1, "content": ["For {{name}}", {"type": "each", "in": "things", "as": "t", "content": ["{{t.what}} {{ t.price | number:2 }}"]}]}"#;
    let (code, out, err) = run(
        &[
            "expand",
            "-",
            "--data",
            data.to_str().unwrap(),
            "--csv",
            &csv,
            "--decimal",
            ",",
        ],
        doc,
    );
    assert_eq!(code, 0, "{err}");
    let filled: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(
        filled["content"],
        serde_json::json!(["For Bob", "Cups 43.50", "Tea 9.00"])
    );
    // Wrong usage.
    let (code, _, err) = run(&["render", "-", "-o", "-", "--data"], doc);
    assert_eq!(code, 2, "{err}");
    let (code, _, err) = run(
        &["render", "-", "-o", "-", "--data", "/nonexistent/d.json"],
        doc,
    );
    assert_eq!(code, 2);
    assert!(err.contains("cannot read /nonexistent/d.json"), "{err}");
    std::fs::write(&data, b"{not json").unwrap();
    let (code, _, err) = run(
        &["render", "-", "-o", "-", "--data", data.to_str().unwrap()],
        doc,
    );
    assert_eq!(code, 2);
    assert!(err.contains("--data") && err.contains("line 1"), "{err}");
    let (code, _, err) = run(&["render", "-", "-o", "-", "--csv", "things"], doc);
    assert_eq!(code, 2);
    assert!(err.contains("name=file.csv"), "{err}");
    let (code, _, err) = run(&["render", "-", "-o", "-", "--decimal", ","], doc);
    assert_eq!(code, 2);
    assert!(err.contains("--decimal goes with --csv"), "{err}");
    let (code, _, err) = run(&["schema", "--data", "x"], b"");
    assert_eq!(code, 2);
    assert!(err.contains("schema takes no data"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn inspect_shows_what_a_word_file_holds() {
    let dir = std::env::temp_dir().join(format!("hieratic-cli-inspect-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("file.docx");
    let path = file.to_str().unwrap();
    let (code, _, err) = run(
        &["render", "-", "-o", path],
        br#"{"hieratic": 1, "content": ["Dear {{name}},", {"type": "table", "rows": [["a", "b"]]}]}"#,
    );
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = run(&["inspect", path], b"");
    assert_eq!(code, 0, "{err}");
    let found: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(found["blocks"][0]["text"], "Dear {{name}},");
    assert_eq!(found["tables"][0]["cells"][0][1], "b");
    assert_eq!(found["placeholders"][0], "{{name}}");
    let (code, report, err) = run(&["accessibility", path], b"");
    assert_eq!(code, 0, "{err}");
    let report: serde_json::Value = serde_json::from_slice(&report).unwrap();
    assert_eq!(report[0]["kind"], "title");
    let (code, _, err) = run(&["accessibility"], b"");
    assert_eq!(code, 2, "{err}");
    // From standard input as well.
    let bytes = std::fs::read(&file).unwrap();
    let (code, again, _) = run(&["inspect", "-"], &bytes);
    assert_eq!((code, again), (0, out));
    // What is no Word file is a problem; what is no file at all is
    // wrong usage.
    let (code, out, err) = run(&["inspect", "-"], b"not a file");
    assert_eq!(code, 1);
    assert!(out.is_empty() && err.contains("cannot be read"), "{err}");
    let (code, out, err) = run(&["inspect", "-", "--json"], b"not a file");
    assert_eq!(code, 1);
    let report = format!("{}{err}", String::from_utf8_lossy(&out));
    let report: serde_json::Value = serde_json::from_str(report.trim()).expect("a report as JSON");
    assert!(report.to_string().contains("cannot be read"), "{report}");
    let (code, _, _) = run(&["inspect"], b"");
    assert_eq!(code, 2);
    let (code, _, err) = run(&["inspect", path, "--file", path], b"");
    assert_eq!(code, 2, "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_password_encrypts_and_opens() {
    let dir = std::env::temp_dir().join(format!("hieratic-cli-password-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let (password, wrong, locked) = (path("p.txt"), path("w.txt"), path("locked.docx"));
    std::fs::write(&password, "\u{feff}Öffne dich\r\n").unwrap();
    std::fs::write(&wrong, "Bleib zu").unwrap();
    let args = ["render", "-", "-o", &locked, "--password-file", &password];
    let (code, _, err) = run(&args, GOOD);
    assert_eq!(code, 0, "{err}");
    let bytes = std::fs::read(&locked).unwrap();
    assert!(bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));
    // Not without the password, and not with another one.
    let (code, _, err) = run(&["inspect", &locked], b"");
    assert_eq!(code, 1);
    assert!(err.contains("--password-file"), "{err}");
    let (code, _, err) = run(&["inspect", &locked, "--password-file", &wrong], b"");
    assert_eq!(code, 2);
    assert!(
        err.contains("does not open") && !err.contains("Bleib"),
        "{err}"
    );
    let (code, out, _) = run(&["inspect", &locked, "--password-file", &password], b"");
    assert_eq!(code, 0);
    assert!(String::from_utf8(out).unwrap().contains("Hello"));
    // A file to change and a template are opened as well.
    let file = format!("--file=f.docx={locked}");
    for json in [
        &br#"{"hieratic": 1, "edit": "f.docx", "changes": [{"replace": {"Hello": "Bye"}}]}"#[..],
        br#"{"hieratic": 1, "template": "f.docx", "content": ["Bye"]}"#,
    ] {
        let key = format!("--password-file={password}");
        let (code, out, err) = run(&["render", "-", "-o", "-", &file, &key], json);
        assert_eq!(code, 0, "{err}");
        assert!(out.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));
        let (code, _, err) = run(&["check", "-", &file], json);
        assert_eq!(code, 1);
        assert!(err.contains("encrypted with a password"), "{err}");
    }
    for (text, says) in [
        ("", "1 to 255"),
        ("a\nb", "alone"),
        (&*"x".repeat(5000), "more than"),
    ] {
        std::fs::write(&wrong, text).unwrap();
        let (code, _, err) = run(&["render", "-", "-o", "-", "--password-file", &wrong], GOOD);
        assert_eq!(code, 2);
        assert!(err.contains(says), "{err}");
    }
    let (code, _, _) = run(&["schema", "--password-file", &password], b"");
    assert_eq!(code, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_damaged_file_is_named_and_the_terminal_is_left_alone() {
    let dir = std::env::temp_dir().join(format!("hieratic-cli-damaged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let (password, locked) = (path("p.txt"), path("l.docx"));
    std::fs::write(&password, "secret").unwrap();
    let args = ["render", "-", "-o", &locked, "--password-file", &password];
    let (code, _, err) = run(&args, GOOD);
    assert_eq!(code, 0, "{err}");
    let bytes = std::fs::read(&locked).unwrap();
    std::fs::write(&locked, &bytes[..700]).unwrap();
    let (code, _, err) = run(&["inspect", &locked, "--password-file", &password], b"");
    assert_eq!(code, 2);
    assert!(
        err.contains("damaged") && !err.contains("hand over the password"),
        "{err}"
    );
    let (code, _, err) = run(&["render", "\u{1b}[2Jx.json", "-o", &path("o.docx")], b"");
    assert_eq!(code, 2);
    assert!(
        !err.contains('\u{1b}') && err.contains("[2Jx.json"),
        "{err}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn messages_add_no_lines_and_hide_nothing() {
    let bad = "{\"hieratic\": 1, \"x\\nok\\u202e\\u009b31m\": 1, \"content\": [{\"type\": \"image\", \"src\": \"a\\nok\\u202e\\u200b\"}]}";
    let hidden = |s: &str| s.contains(['\u{202e}', '\u{9b}', '\u{200b}', '\u{1b}']);
    let (code, out, err) = run(&["check", "-"], bad.as_bytes());
    assert_eq!((code, out.len()), (1, 0));
    assert!(!hidden(&err) && err.lines().count() == 2, "{err}");
    let (_, out, _) = run(&["check", "-", "--json"], bad.as_bytes());
    let out = String::from_utf8(out).unwrap();
    assert!(!hidden(&out), "{out}");
    let (code, _, err) = run(&["check", "no\nok\u{202e}.json"], b"");
    assert_eq!(code, 2);
    assert!(!hidden(&err) && err.lines().count() == 2, "{err}");
    // What a file holds is printed as JSON, with such signs escaped.
    let text = "{\"hieratic\": 1, \"content\": [\"a\\u202eb\"]}";
    let (code, file, err) = run(&["render", "-", "-o", "-"], text.as_bytes());
    assert_eq!(code, 0, "{err}");
    let (code, out, err) = run(&["inspect", "-"], &file);
    assert_eq!(code, 0, "{err}");
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("a\\u202eb") && !hidden(&out), "{out}");
}

#[test]
fn the_format_is_told_in_pieces() {
    let (code, all, _) = run(&["example"], b"");
    let all = String::from_utf8(all).unwrap();
    assert_eq!(code, 0);
    assert!(
        all.lines().count() > 60 && all.contains("\ntable "),
        "{all}"
    );
    let (code, out, _) = run(&["schema", "table"], b"");
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 0);
    assert!(
        out.len() < 34_000 && out.contains("\"column_align\""),
        "{}",
        out.len()
    );
    let (code, out, _) = run(&["example", "table"], b"");
    assert_eq!(code, 0);
    let (code, _, err) = run(&["check", "-"], &out);
    assert_eq!(code, 0, "{err}");
    // A name that is wrong brings the ones there are.
    for command in ["schema", "example"] {
        let (code, out, err) = run(&[command, "tabel"], b"");
        assert!(code == 2 && out.is_empty());
        assert!(
            err.contains("Did you mean \"table\"?") && err.contains("running_heading"),
            "{err}"
        );
    }
    let file = std::env::temp_dir().join(format!("hieratic-example-{}.json", std::process::id()));
    let (code, text, _) = run(&["example", "table", "-o", file.to_str().unwrap()], b"");
    assert!(code == 0 && text.is_empty());
    assert_eq!(std::fs::read(&file).unwrap(), out);
    std::fs::remove_file(&file).unwrap();
    let (code, _, err) = run(&["example", "table", "--data", "x"], b"");
    assert_eq!(code, 2);
    assert!(err.contains("example takes no data"), "{err}");
}

#[test]
fn warnings_are_shown_and_do_no_harm() {
    let json =
        br#"{"hieratic": 1, "content": [{"type": "heading", "numbered": true, "text": "a"}]}"#;
    let (code, _, err) = run(&["check", "-"], json);
    assert_eq!(code, 0);
    assert!(
        err.starts_with("warning: /content/0/numbered: has no effect") && err.ends_with("ok\n"),
        "{err}"
    );
    let (code, out, _) = run(&["check", "-", "--json"], json);
    let out = String::from_utf8(out).unwrap();
    assert!(code == 0 && out.contains("\"ok\": true") && out.contains("\"warnings\""));
    let (code, out, err) = run(&["render", "-", "-o", "-"], json);
    assert!(code == 0 && out.starts_with(b"PK") && err.starts_with("warning: "));
}
