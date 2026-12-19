//! The findings of the thirteenth review: tracked edits of files, stored
//! values, what removal leaves, limits.

mod common;

use common::{Package, in_part};
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};
use std::fmt::Write as _;

const DOCUMENT: &str = "word/document.xml";
const ME: &str = r#""track_changes": {"author": "Me"}"#;

fn made(json: &str) -> Vec<u8> {
    hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn try_edit(file: &[u8], rest: &str) -> Result<Vec<u8>, String> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options).map_err(|e| e.to_string())
}

#[track_caller]
fn edit(file: &[u8], rest: &str) -> Vec<u8> {
    try_edit(file, rest).unwrap_or_else(|e| panic!("{e}"))
}

/// Makes changes that are shown as tracked.
#[track_caller]
fn tracked(file: &[u8], changes: &str) -> Vec<u8> {
    edit(file, &format!(r#"{ME}, "changes": [{changes}]"#))
}

#[track_caller]
fn settled(file: &[u8], how: &str) -> Vec<u8> {
    edit(file, &format!(r#""changes": [{{{how}}}]"#))
}

/// A file with this text, written as Word stores it.
fn with_body(body: &str) -> Vec<u8> {
    let file = made(r#"{"hieratic": 1, "content": ["x"]}"#);
    in_part(&file, DOCUMENT, |text| {
        let start = text.find("<w:body>").unwrap() + "<w:body>".len();
        let end = text.rfind("<w:sectPr").unwrap();
        format!("{}{body}{}", &text[..start], &text[end..])
    })
}

/// The file with more parts in it.
fn with_parts(file: &[u8], parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    for entry in read(file, ZipLimits::default()).unwrap() {
        if !parts.iter().any(|(name, _)| *name == entry.name) {
            zip.add(&entry.name, &entry.data).unwrap();
        }
    }
    for (name, data) in parts {
        zip.add(name, data.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

fn part(file: &[u8], name: &str) -> String {
    let p = Package::open(file);
    let data = p.parts.get(name).unwrap_or_else(|| panic!("no {name}"));
    String::from_utf8(data.clone()).unwrap()
}

/// What stands in the text, without the last section.
fn body(file: &[u8]) -> String {
    let text = part(file, DOCUMENT);
    let start = text.find("<w:body>").unwrap() + "<w:body>".len();
    let end = text.rfind("<w:sectPr").unwrap();
    text[start..end].replace(" xml:space=\"preserve\"", "")
}

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn row(cells: &str) -> String {
    format!("<w:tr>{cells}</w:tr>")
}

fn cell(props: &str, text: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/>{props}</w:tcPr>{}</w:tc>"#,
        p(text)
    )
}

fn table(rows: &str) -> String {
    format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>{rows}</w:tbl>"#
    )
}

fn store(file: &[u8]) -> String {
    let p = Package::open(file);
    let store = p.parts.iter().find(|(n, d)| {
        n.starts_with("customXml/item") && d.windows(18).any(|w| w == b"urn:hieratic:form\"")
    });
    String::from_utf8(store.expect("the data").1.clone()).unwrap()
}

const FORM: &str = r#"{"hieratic": 1, "content": [
  ["Name: ", {"type": "control", "tag": "name", "bind": "name"}],
  ["City: ", {"type": "control", "tag": "city", "bind": "city"}],
  ["Again: ", {"type": "control", "tag": "n2", "bind": "name"}],
  ["Plan: ", {"type": "control", "tag": "plan", "kind": "choice", "bind": "plan", "options": [{"text": "Basic", "value": "p1"}, {"text": "Premium", "value": "p2"}]}]]}"#;

/// 1.
#[test]
fn an_empty_bound_control_stores_what_it_is_given() {
    let file = made(FORM);
    let one = edit(&file, r#""changes": [{"control": "name", "text": "Ann"}]"#);
    Package::open(&one).assert_sound();
    assert!(store(&one).contains("<name>Ann</name>"), "{}", store(&one));
    // The other place with the value shows it, and the rest still waits.
    let text = Package::open(&one).text();
    assert!(text.contains("Again: Ann"), "{text}");
    assert_eq!(body(&one).matches("<w:showingPlcHdr/>").count(), 2);
    let all = edit(
        &one,
        r#""changes": [{"control": "city", "text": "Kiel"}, {"control": "plan", "text": "Premium"}]"#,
    );
    for piece in ["<name>Ann</name>", "<city>Kiel</city>", "<plan>p2</plan>"] {
        assert!(store(&all).contains(piece), "{piece}: {}", store(&all));
    }
}

/// 8.
#[test]
fn rejecting_brings_the_prompt_back() {
    let file = made(FORM);
    let new = tracked(
        &file,
        r#"{"control": "name", "text": "Ann"}, {"control": "plan", "text": "Basic"}"#,
    );
    assert!(store(&new).contains("<name>Ann</name>"));
    let old = settled(&new, r#""reject": true"#);
    assert_eq!(body(&old).matches("<w:showingPlcHdr/>").count(), 4);
    assert!(!store(&old).contains("Click") && !store(&old).contains("Ann"));
    assert!(store(&old).contains("<name/>"), "{}", store(&old));
    assert!(body(&old).find("<w:showingPlcHdr/>") < body(&old).find("<w:dataBinding"));
    let kept = settled(&new, r#""accept": true"#);
    assert_eq!(body(&kept).matches("<w:showingPlcHdr/>").count(), 1);
    // A choice remembers what belongs to the text it shows.
    let file = with_body(
        r#"<w:p><w:sdt><w:sdtPr><w:tag w:val="l"/><w:dropDownList w:lastValue="a"><w:listItem w:displayText="A" w:value="a"/><w:listItem w:displayText="B" w:value="b"/></w:dropDownList></w:sdtPr><w:sdtContent><w:r><w:t>A</w:t></w:r></w:sdtContent></w:sdt></w:p>"#,
    );
    let new = tracked(&file, r#"{"control": "l", "text": "B"}"#);
    assert!(body(&new).contains(r#"w:lastValue="b""#));
    let old = settled(&new, r#""reject": true"#);
    assert!(body(&old).contains(r#"w:lastValue="a""#), "{}", body(&old));
}

/// 2.
#[test]
fn nothing_empty_is_left_by_settling() {
    let around = [
        ("w:smartTag", r#"w:element="x""#),
        ("w:customXml", r#"w:element="x""#),
        ("w:bdo", r#"w:val="rtl""#),
        ("w:fldSimple", r#"w:instr=" DATE ""#),
    ];
    let end = table(&row(&cell("", "r"))) + &p("z");
    for (name, attr) in around {
        let inner = format!("<{name} {attr}><w:r><w:t>b</w:t></w:r></{name}>");
        let file = with_body(&format!("{}<w:p>{inner}</w:p>{end}", p("a")));
        let new = tracked(&file, r#"{"block": 2, "remove": true}"#);
        let gone = settled(&new, r#""accept": true"#);
        assert_eq!(body(&gone), p("a") + &end, "{name}");
        let text = Package::open(&settled(&new, r#""reject": true"#)).text();
        assert!(text.starts_with("a\nb\nr"), "{name}: {text}");
    }
    // A simple field goes as a whole, not only the text it shows.
    let file = with_body(&format!(
        r#"{}<w:p><w:fldSimple w:instr=" DATE "><w:r><w:t>b</w:t></w:r></w:fldSimple></w:p>{end}"#,
        p("a")
    ));
    let new = body(&tracked(&file, r#"{"block": 2, "remove": true}"#));
    assert!(!new.contains("w:fldSimple"), "{new}");
    assert!(
        new.contains("<w:delInstrText> DATE </w:delInstrText>"),
        "{new}"
    );
    // Links: the address goes with the text, whichever way.
    let file = made(
        r#"{"hieratic": 1, "content": ["a", ["x ", {"type": "link", "to": "https://secret.example/", "text": "s"}], "z"]}"#,
    );
    let rels = "word/_rels/document.xml.rels";
    let gone = settled(
        &tracked(&file, r#"{"block": 2, "remove": true}"#),
        r#""accept": true"#,
    );
    assert_eq!(body(&gone), p("a") + &p("z"));
    assert!(!part(&gone, rels).contains("secret"));
    let new = tracked(
        &gone,
        r#"{"after": 1, "content": [["", {"type": "link", "to": "https://new.example/", "text": "n"}]]}"#,
    );
    assert!(part(&new, rels).contains("new.example"));
    let old = settled(&new, r#""reject": true"#);
    assert_eq!(body(&old), p("a") + &p("z"));
    assert!(!part(&old, rels).contains("new.example"));
    // A table of which all rows went, one of them in an element around it.
    let held = format!(
        r#"<w:customXml w:element="x">{}</w:customXml>"#,
        row(&cell("", "2"))
    );
    let file = with_body(&format!(
        "{}{}{}",
        p("p"),
        table(&(row(&cell("", "1")) + &held)),
        p("q")
    ));
    let new = tracked(&file, r#"{"block": 2, "remove": true}"#);
    let gone = settled(&new, r#""accept": true"#);
    assert_eq!(body(&gone), p("p") + &p("q"));
}

/// 3.
#[test]
fn deep_and_long_files_stay_within_bounds() {
    // What stands in many elements is not copied at every level.
    let mut deep = String::new();
    for i in 0..120 {
        let _ = write!(deep, r#"<w:ins w:id="{i}" w:author="B">"#);
    }
    deep.push_str(&"<w:r><w:t>w </w:t></w:r>".repeat(3000));
    deep.push_str("<w:r><w:t>last</w:t></w:r>");
    deep.push_str(&"</w:ins>".repeat(120));
    let file = with_body(&format!("<w:p>{deep}</w:p>"));
    let new = tracked(&file, r#"{"replace": {"last": "end"}}"#);
    assert!(body(&new).contains("<w:delText>last</w:delText>"));
    // Every end of many paragraphs goes, and their text stays.
    let gone = r#"<w:p><w:pPr><w:rPr><w:del w:id="1" w:author="B"/></w:rPr></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#;
    let file = with_body(&(gone.repeat(20_000) + &p("z")));
    let start = std::time::Instant::now();
    let one = settled(&file, r#""accept": true"#);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    assert_eq!(body(&one).matches("<w:p>").count(), 1);
    assert_eq!(body(&one).matches("<w:t>a</w:t>").count(), 20_000);
}

/// 4.
#[test]
fn a_field_is_exchanged_as_a_whole() {
    let field = |inner: &str| {
        format!(
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> REF tot </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{inner}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
        )
    };
    let line = |inner: &str| {
        format!(
            "<w:p><w:r><w:t>In 2025 we sold </w:t></w:r>{inner}<w:r><w:t> more.</w:t></w:r></w:p>"
        )
    };
    let usual = field("<w:r><w:t>2025 units</w:t></w:r>");
    let file = with_body(&line(&usual));
    let new = tracked(&file, r#"{"replace": {"2025": "2026"}}"#);
    let text = |f: &[u8]| Package::open(f).text();
    assert_eq!(
        text(&settled(&new, r#""accept": true"#)).trim_end(),
        "In 2026 we sold 2026 units more."
    );
    assert_eq!(
        text(&settled(&new, r#""reject": true"#)).trim_end(),
        "In 2025 we sold 2025 units more."
    );
    // A field that begins in a link and ends behind it.
    let cut = usual.find("<w:r><w:t>2025 units").unwrap();
    let odd = format!(
        r#"<w:hyperlink w:anchor="a">{}</w:hyperlink>{}"#,
        &usual[..cut],
        &usual[cut..]
    );
    let file = with_body(&line(&odd));
    let new = tracked(&file, r#"{"replace": {"2025": "2026"}}"#);
    assert_eq!(
        text(&settled(&new, r#""accept": true"#)).trim_end(),
        "In 2026 we sold 2026 units more."
    );
}

/// 5.
#[test]
fn new_content_may_bring_changes_of_its_own() {
    let file = with_body(&(p("a") + &p("z")));
    let new = tracked(
        &file,
        r#"{"after": 1, "content": [
          ["n", {"type": "deleted", "text": "GHOST"}, {"type": "inserted", "text": "more"}],
          {"type": "deleted", "content": ["GHOST block"]},
          {"type": "table", "rows": [{"change": "inserted", "cells": ["r1"]}, {"change": "deleted", "cells": ["GHOST row"]}]}]}"#,
    );
    let text = body(&new);
    for wrong in [r#"<w:ins w:id="1" w:author="Me"><w:ins"#, "<w:trPr><w:del"] {
        assert!(!text.contains(wrong), "{wrong}: {text}");
    }
    for props in text
        .split("<w:trPr>")
        .skip(1)
        .map(|t| &t[..t.find("</w:trPr>").unwrap()])
    {
        assert_eq!(props.matches("<w:ins ").count(), 1, "{props}");
        assert!(props.matches("<w:del ").count() <= 1, "{props}");
    }
    let old = settled(&new, r#""reject": true"#);
    assert!(
        body(&old).starts_with(&(p("a") + &p("z"))),
        "{}",
        body(&old)
    );
    assert!(!body(&old).contains("GHOST"));
    let now = Package::open(&settled(&new, r#""accept": true"#)).text();
    assert!(
        !now.contains("GHOST") && now.contains("nmore") && now.contains("r1"),
        "{now}"
    );
}

/// 6.
#[test]
fn every_change_has_a_number_of_its_own() {
    let numbers = |file: &[u8]| {
        let text = body(file);
        let mut all: Vec<String> = ["<w:ins ", "<w:del "]
            .iter()
            .flat_map(|name| text.split(name).skip(1))
            .map(|t| {
                let at = t.find("w:id=\"").unwrap() + 6;
                t[at..at + t[at..].find('"').unwrap()].to_owned()
            })
            .collect();
        all.sort();
        all
    };
    let file = with_body(
        r#"<w:p><w:ins w:id="7" w:author="Bob"><w:r><w:t>one two three</w:t></w:r></w:ins></w:p><w:p><w:ins w:id="8" w:author="Bob"><w:r><w:t>gone</w:t></w:r></w:ins></w:p><w:p><w:r><w:t>z</w:t></w:r></w:p>"#,
    );
    let new = tracked(
        &file,
        r#"{"replace": {"two": "2"}}, {"block": 2, "remove": true}"#,
    );
    let all = numbers(&new);
    let mut once = all.clone();
    once.dedup();
    assert_eq!(all, once);
    assert!(all.contains(&"7".to_owned()) && all.contains(&"8".to_owned()));
    assert_eq!(body(&new).matches(r#"w:author="Bob""#).count(), 4);
}

/// 7.
#[test]
fn a_row_is_taken_out_once() {
    let taken = r#"<w:trPr><w:del w:id="5" w:author="Bob"/></w:trPr>"#;
    let file = with_body(
        &(table(&format!(
            "{}{}",
            row(&cell("", "1")),
            row(&format!("{taken}{}", cell("", "2")))
        )) + &p("z")),
    );
    let new = body(&tracked(&file, r#"{"table": 1, "row": 2, "remove": true}"#));
    assert!(new.contains(taken), "{new}");
}

/// 9.
#[test]
fn a_bookmark_keeps_its_old_words() {
    let file = with_body(
        r#"<w:p><w:r><w:t>see </w:t></w:r><w:bookmarkStart w:id="60" w:name="big"/><w:r><w:t>old words</w:t></w:r><w:bookmarkEnd w:id="60"/><w:r><w:t> end</w:t></w:r></w:p>"#,
    );
    let new = tracked(&file, r#"{"bookmark": "big", "text": "new"}"#);
    assert_eq!(
        body(&settled(&new, r#""reject": true"#)),
        r#"<w:p><w:r><w:t>see </w:t></w:r><w:bookmarkStart w:id="60" w:name="big"/><w:r><w:t>old words</w:t></w:r><w:bookmarkEnd w:id="60"/><w:r><w:t> end</w:t></w:r></w:p>"#
    );
    assert_eq!(
        body(&settled(&new, r#""accept": true"#)),
        r#"<w:p><w:r><w:t>see </w:t></w:r><w:bookmarkStart w:id="60" w:name="big"/><w:r><w:t>new</w:t></w:r><w:bookmarkEnd w:id="60"/><w:r><w:t> end</w:t></w:r></w:p>"#
    );
}

/// 10.
#[test]
fn the_last_line_keeps_its_height() {
    let file = with_body(&(p("a") + "<w:p/>"));
    let new = tracked(
        &file,
        r#"{"content": [{"type": "table", "rows": [["n"]]}]}"#,
    );
    assert_eq!(body(&settled(&new, r#""reject": true"#)), p("a") + "<w:p/>");
    // The same for the look of the sign at the end.
    let bold = r#"<w:p><w:pPr><w:jc w:val="left"/><w:rPr><w:b/></w:rPr></w:pPr><w:r><w:t>b</w:t></w:r></w:p>"#;
    let file = with_body(&(p("a") + bold));
    for change in [
        r#"{"content": ["x", "y"]}"#,
        r#"{"block": 2, "content": ["x", "y"]}"#,
        r#"{"block": 2, "remove": true}"#,
    ] {
        let old = settled(&tracked(&file, change), r#""reject": true"#);
        assert_eq!(body(&old), p("a") + bold, "{change}");
    }
    // Word cannot settle a changed look of the very last sign.
    let new = tracked(&file, r#"{"content": ["x", "y"]}"#);
    assert!(!body(&new).contains("w:rPrChange"));
}

/// 11.
#[test]
fn a_comment_takes_its_links_with_it() {
    let file = made(
        r#"{"hieratic": 1, "content": [["a ", {"type": "comment", "text": "b", "comment": ["SECRET"], "author": "Zed", "resolved": true}], "z"]}"#,
    );
    let start = part(&file, "word/comments.xml");
    let id = {
        let at = start.find("w14:paraId=\"").expect("a number") + 12;
        start[at..at + 8].to_owned()
    };
    let at = start.rfind("</w:p>").unwrap();
    let comments = format!(
        r#"{}<w:hyperlink r:id="rId77"><w:r><w:t>l</w:t></w:r></w:hyperlink>{}"#,
        &start[..at],
        &start[at..]
    );
    let file = with_parts(
        &file,
        &[
            ("word/comments.xml", &comments),
            (
                "word/_rels/comments.xml.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId77" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://secret.example/" TargetMode="External"/></Relationships>"#,
            ),
        ],
    );
    assert!(part(&file, "word/commentsExtended.xml").contains(&id));
    let gone = edit(&file, r#""changes": [{"block": 1, "remove": true}]"#);
    for (name, data) in &Package::open(&gone).parts {
        let text = String::from_utf8_lossy(data).to_lowercase();
        assert!(!text.contains("secret"), "{name}: {text}");
    }
    assert!(!part(&gone, "word/commentsExtended.xml").contains(&id));
}

/// 12., 17.
#[test]
fn joined_cells_are_settled() {
    let change = |attrs: &str| format!(r#"<w:cellMerge w:id="1" w:author="B" {attrs}/>"#);
    let file = with_body(
        &(table(&format!(
            "{}{}{}",
            row(&cell(&change(r#"w:vMerge="rest""#), "a")),
            row(&cell(&change(r#"w:vMerge="cont""#), "b")),
            row(&cell(
                &format!("<w:vMerge/>{}", change(r#"w:vMergeOrig="rest""#)),
                "c"
            )),
        )) + &p("z")),
    );
    let first = r#"<w:vMerge w:val="restart"/>"#;
    let rows = |cells: [&str; 3]| {
        let rows: String = cells
            .iter()
            .zip(["a", "b", "c"])
            .map(|(m, t)| row(&cell(m, t)))
            .collect();
        table(&rows) + &p("z")
    };
    assert_eq!(
        body(&settled(&file, r#""accept": true"#)),
        rows([first, "<w:vMerge/>", ""])
    );
    assert_eq!(
        body(&settled(&file, r#""reject": true"#)),
        rows(["", "", first])
    );
    // The row in which cells joined downwards begin goes.
    let file = with_body(
        &(table(&format!(
            "{}{}{}",
            row(&cell(first, "a")),
            row(&cell("<w:vMerge/>", "")),
            row(&cell("<w:vMerge/>", ""))
        )) + &p("z")),
    );
    let new = tracked(&file, r#"{"table": 1, "row": 1, "remove": true}"#);
    let text = body(&settled(&new, r#""accept": true"#));
    assert_eq!(text.matches(first).count(), 1, "{text}");
    assert!(text.find(first) < text.find("<w:vMerge/>"), "{text}");
}

/// 13.
#[test]
fn text_for_bound_controls_counts() {
    let mut content = String::from(r#"{"type": "control", "tag": "a", "bind": "n"}"#);
    for _ in 0..400 {
        content.push_str(r#", " ", {"type": "control", "bind": "n"}"#);
    }
    let file = made(&format!(
        r#"{{"hieratic": 1, "content": [["", {content}]]}}"#
    ));
    let prompt = "Click or tap here to enter text.";
    let file = in_part(&file, DOCUMENT, |t| t.replacen(prompt, "{{ t }}", 1));
    let long = "a".repeat(400_000);
    let trouble = try_edit(
        &file,
        &format!(r#""changes": [{{"fill": true}}], "data": {{"t": "{long}"}}"#),
    )
    .expect_err("too much");
    assert!(
        trouble.contains("add more than a file may hold"),
        "{trouble}"
    );
}

/// 14., 15., 16., 22.
#[test]
fn all_kinds_of_changes_are_settled() {
    // Deleted by somebody else in what was moved away.
    let taken = r#"<w:del w:id="2" w:author="Bob"><w:r><w:delText>d</w:delText></w:r></w:del>"#;
    let file = with_body(&format!(
        r#"<w:p><w:moveFrom w:id="1" w:author="Ann"><w:r><w:t>k</w:t></w:r>{taken}</w:moveFrom></w:p>"#
    ));
    assert_eq!(
        body(&settled(&file, r#""reject": true, "author": "Ann""#)),
        format!("<w:p><w:r><w:t>k</w:t></w:r>{taken}</w:p>")
    );
    // A control that was added, or taken out, and its content was not.
    let control = |kind: &str| {
        format!(
            r#"<w:p><w:customXml{kind}RangeStart w:id="1" w:author="B"/><w:sdt><w:sdtPr><w:tag w:val="c"/></w:sdtPr><w:sdtContent><w:customXml{kind}RangeEnd w:id="1"/><w:r><w:t>in</w:t></w:r><w:customXml{kind}RangeStart w:id="2" w:author="B"/></w:sdtContent></w:sdt><w:customXml{kind}RangeEnd w:id="2"/></w:p>"#
        )
    };
    let with = r#"<w:p><w:sdt><w:sdtPr><w:tag w:val="c"/></w:sdtPr><w:sdtContent><w:r><w:t>in</w:t></w:r></w:sdtContent></w:sdt></w:p>"#;
    for (kind, accept, reject) in [("Ins", with, p("in")), ("Del", &*p("in"), with.to_owned())] {
        let file = with_body(&control(kind));
        assert_eq!(body(&settled(&file, r#""accept": true"#)), accept, "{kind}");
        assert_eq!(body(&settled(&file, r#""reject": true"#)), reject, "{kind}");
        let seen = hieratic::inspect(&file, &hieratic::Limits::default()).unwrap();
        let changes = seen["tracked_changes"].to_string();
        assert_eq!(changes.matches("\"author\":\"B\"").count(), 1, "{changes}");
    }
    // Columns and numbers that were changed, and nothing else.
    let grid = r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="1"/><w:tblGridChange w:id="1"><w:tblGrid><w:gridCol w:w="2"/></w:tblGrid></w:tblGridChange></w:tblGrid>"#;
    let file = with_body(&format!("{grid}{}</w:tbl>{}", row(&cell("", "a")), p("z")));
    for (how, wide) in [("accept", 1), ("reject", 2)] {
        let text = body(&settled(&file, &format!(r#""{how}": true"#)));
        let grid = format!(r#"<w:tblGrid><w:gridCol w:w="{wide}"/></w:tblGrid>"#);
        assert!(text.contains(&grid), "{text}");
    }
    let file = with_body(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/><w:numberingChange w:id="1" w:author="B" w:original="."/></w:numPr></w:pPr><w:r><w:t>n</w:t></w:r></w:p>"#,
    );
    assert!(!body(&settled(&file, r#""accept": true"#)).contains("numberingChange"));
    // Both ends of what was moved go one way, whichever block is named.
    let moved = |way: &str, id: u32| {
        format!(
            r#"<w:move{way}RangeStart w:id="{id}" w:author="E" w:name="m"/><w:p><w:pPr><w:rPr><w:move{way} w:id="{id}1" w:author="E"/></w:rPr></w:pPr><w:move{way} w:id="{id}2" w:author="E"><w:r><w:t>moved</w:t></w:r></w:move{way}></w:p><w:move{way}RangeEnd w:id="{id}"/>"#
        )
    };
    let file = with_body(&(moved("From", 8) + &p("b") + &moved("To", 9) + &p("z")));
    for block in [1, 3] {
        assert_eq!(
            body(&settled(
                &file,
                &format!(r#""accept": true, "block": {block}"#)
            )),
            p("b") + &p("moved") + &p("z")
        );
        assert_eq!(
            body(&settled(
                &file,
                &format!(r#""reject": true, "block": {block}"#)
            )),
            p("moved") + &p("b") + &p("z")
        );
    }
    // Somebody without a name, and one with a long one.
    let long = "L".repeat(120);
    let file = with_body(&format!(
        r#"<w:p><w:ins w:id="1"><w:r><w:t>n</w:t></w:r></w:ins><w:ins w:id="2" w:author="{long}"><w:r><w:t>l</w:t></w:r></w:ins><w:r><w:t>z</w:t></w:r></w:p>"#
    ));
    let seen = hieratic::inspect(&file, &hieratic::Limits::default()).unwrap();
    let shown: Vec<&str> = seen["tracked_changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["author"].as_str().unwrap())
        .collect();
    assert_eq!(shown[0], "");
    let text = |how: &str| Package::open(&settled(&file, how)).text();
    assert_eq!(text(r#""reject": true, "author": """#).trim_end(), "lz");
    let how = format!(r#""reject": true, "author": "{}""#, shown[1]);
    assert_eq!(text(&how).trim_end(), "nz");
}

/// 18.
#[test]
fn a_reading_aid_is_deleted_text_as_well() {
    let file = with_body(&format!(
        r#"{}<w:p><w:r><w:ruby><w:rubyPr/><w:rt><w:r><w:t>R</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>B</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>{}"#,
        p("a"),
        p("z")
    ));
    let new = tracked(&file, r#"{"block": 2, "remove": true}"#);
    assert_eq!(body(&new).matches("<w:delText>").count(), 2);
    assert_eq!(body(&settled(&new, r#""reject": true"#)), body(&file));
}

/// 19.
#[test]
fn names_of_parts_are_read_however_they_are_written() {
    let pixel = "word/media/image1.png";
    let file = {
        let mut files = Files::new();
        let logo = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/assets/logo.png"
        );
        files.insert("logo.png", std::fs::read(logo).unwrap());
        let options = Options {
            files,
            ..Options::default()
        };
        let json = r#"{"hieratic": 1, "content": [{"type": "image", "src": "logo.png", "alt": "L"}, "z"]}"#;
        hieratic::render(json.as_bytes(), &options).unwrap()
    };
    let rels = "word/_rels/document.xml.rels";
    assert!(part(&file, rels).contains("media/image1.png"));
    for odd in [
        "media/%69mage1.png",
        "media\\image1.png",
        "MEDIA/image1.PNG",
    ] {
        let other = in_part(&file, rels, |t| t.replace("media/image1.png", odd));
        let gone = edit(&other, r#""changes": [{"block": 1, "remove": true}]"#);
        assert!(!Package::open(&gone).parts.contains_key(pixel), "{odd}");
        // Still used by the other name.
        let other = in_part(&file, rels, |t| {
            t.replace(
                "</Relationships>",
                &format!(
                    r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{odd}"/></Relationships>"#
                ),
            )
        });
        let left = edit(&other, r#""changes": [{"block": 1, "remove": true}]"#);
        assert!(Package::open(&left).parts.contains_key(pixel), "{odd}");
    }
}

/// 20.
#[test]
fn a_control_with_nothing_left_goes() {
    let file = with_body(&format!(
        r#"{}<w:sdt><w:sdtPr/><w:sdtContent>{}{}{}</w:sdtContent></w:sdt>{}"#,
        p("a"),
        p("{{#if no}}"),
        p("b"),
        p("{{/if}}"),
        p("z")
    ));
    let filled = edit(
        &file,
        r#""changes": [{"fill": true}], "data": {"no": false}"#,
    );
    assert_eq!(body(&filled), p("a") + &p("z"));
    let filled = edit(
        &file,
        r#""changes": [{"fill": true}], "data": {"no": true}"#,
    );
    assert!(body(&filled).contains(&p("b")));
}

/// 23.
#[test]
fn a_rejected_heading_leaves_no_bookmark() {
    let file = made(
        r#"{"hieratic": 1, "content": [{"type": "contents"}, {"type": "heading", "level": 1, "text": "One"}, "z"]}"#,
    );
    let before = body(&file).matches("<w:bookmarkStart").count();
    let new = tracked(
        &file,
        r#"{"after": 2, "content": [{"type": "heading", "level": 1, "text": "Two"}]}"#,
    );
    let old = settled(&new, r#""reject": true"#);
    assert_eq!(body(&old).matches("<w:bookmarkStart").count(), before);
}
