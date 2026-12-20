//! Codes to scan.

mod common;

use common::{problems, render_content};

fn xml(content: &str) -> String {
    let p = render_content(&format!("[{content}]"));
    p.assert_sound();
    p.raw("word/document.xml")
}

#[track_caller]
fn refused(content: &str, piece: &str) {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let found = problems(&json);
    assert!(
        found.iter().any(|p| p.contains(piece)),
        "{content}: {found:?}"
    );
}

#[test]
fn every_kind_is_drawn() {
    for (kind, value) in [
        ("qr", "https://example.org"),
        ("code128", "PARCEL-0042"),
        ("ean13", "4006381333931"),
        ("ean8", "73513537"),
        ("upca", "036000291452"),
        ("code39", "AB-12"),
        ("itf", "123456"),
        ("itf14", "12345678901231"),
        ("gs1-128", "(01)04012345678901(10)AB1"),
        ("datamatrix", "SN 1"),
        ("gs1-datamatrix", "(01)04012345678901"),
        ("aztec", "Hello"),
        ("pdf417", "M1EXAMPLE"),
    ] {
        let x = xml(&format!(
            r#"{{"type": "barcode", "kind": "{kind}", "value": "{value}"}}"#
        ));
        assert!(
            x.contains("<wpg:wgp>") && x.contains("<a:custGeom>"),
            "{kind}"
        );
        // The description says what the code says, for who cannot see it.
        assert!(x.contains("descr=\""), "{kind}");
    }
    // Also in a line, and in a header.
    let x = xml(r#"["See ", {"type": "barcode", "value": "x", "width": "1cm"}, "."]"#);
    assert!(x.contains("<wp:inline"));
}

#[test]
fn the_check_digit_is_worked_out_or_checked() {
    let x = xml(r#"{"type": "barcode", "kind": "ean13", "value": "400638133393"}"#);
    let digits: String = x
        .split("<w:t")
        .skip(1)
        .filter_map(|t| t.split_once('>')?.1.split('<').next())
        .collect();
    assert_eq!(digits, "4006381333931");
    refused(
        r#"{"type": "barcode", "kind": "ean13", "value": "4006381333930"}"#,
        "check digit",
    );
    for (kind, value) in [
        ("ean8", "12"),
        ("code39", "ü"),
        ("itf", "12a"),
        ("gs1-128", "no brackets"),
        ("qr", ""),
    ] {
        refused(
            &format!(r#"{{"type": "barcode", "kind": "{kind}", "value": "{value}"}}"#),
            "/content/0",
        );
    }
}

#[test]
fn too_much_for_a_code_is_refused() {
    let long = "x".repeat(5000);
    refused(
        &format!(r#"{{"type": "barcode", "value": "{long}"}}"#),
        "/content/0",
    );
    // Many large codes end at the limit for elements, not in a huge file.
    let one = format!(r#"{{"type": "barcode", "value": "{}"}}"#, "x".repeat(2000));
    let many = vec![one; 800].join(",");
    let begin = std::time::Instant::now();
    let json = format!(r#"{{"hieratic": 1, "content": [{many}]}}"#);
    let made = hieratic::render(json.as_bytes(), &hieratic::Options::default());
    if let Ok(bytes) = &made {
        assert!(bytes.len() < 128 << 20);
    }
    assert!(begin.elapsed().as_secs() < 60, "{:?}", begin.elapsed());
}

#[test]
fn colours_no_scanner_reads_are_told() {
    for (looks, count) in [
        (r#""color": "navy""#, 0),
        (r#""color": "white", "background": "black""#, 1),
        (r#""color": "yellow""#, 1),
        (r#""background": "black""#, 1),
    ] {
        let json = format!(
            r#"{{"hieratic": 1, "content": [{{"type": "barcode", "value": "x", {looks}}}]}}"#
        );
        let told = hieratic::examine(json.as_bytes(), &hieratic::Options::default()).unwrap();
        assert_eq!(told.len(), count, "{looks}: {told:?}");
    }
}
