//! Changes to a file that are shown as tracked, and tracked changes of a
//! file that are accepted or rejected. That Word comes to the same texts
//! was checked by letting Word itself accept and reject all of them.

mod common;

use common::Package;
use hieratic::xml::Element;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};
use std::fmt::Write as _;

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
    let bytes = try_edit(file, rest).unwrap_or_else(|e| panic!("{e}"));
    Package::open(&bytes).assert_sound();
    bytes
}

fn settled(file: &[u8], way: &str) -> Vec<u8> {
    edit(file, &format!(r#""changes": [{{"{way}": true}}]"#))
}

/// The text of a file with its changes: `{+new}`, `{-gone}`, the same
/// behind `¶` for the ends of paragraphs and in front of rows.
fn shape(file: &[u8]) -> String {
    fn marks(props: Option<&Element>) -> String {
        props
            .iter()
            .flat_map(|p| p.elements())
            .filter_map(|e| match e.name.as_str() {
                "w:ins" => Some('+'),
                "w:del" => Some('-'),
                _ => None,
            })
            .collect()
    }
    fn line(e: &Element, out: &mut String) {
        for c in e.elements() {
            match c.name.as_str() {
                "w:t" | "w:delText" => out.push_str(&c.text()),
                "w:ins" => {
                    out.push_str("{+");
                    line(c, out);
                    out.push('}');
                }
                "w:del" => {
                    out.push_str("{-");
                    line(c, out);
                    out.push('}');
                }
                "w:footnoteReference" => out.push('^'),
                "w:tab" => out.push('\t'),
                "w:drawing" => out.push('@'),
                "w:pPr" | "w:rPr" | "w:sdtPr" | "mc:Fallback" => {}
                _ => line(c, out),
            }
        }
    }
    fn text(e: &Element, out: &mut Vec<String>) {
        for c in e.elements() {
            match c.name.as_str() {
                "w:p" => {
                    let props = c.child("w:pPr");
                    let mut s = String::new();
                    if let Some(style) = props
                        .and_then(|p| p.child("w:pStyle"))
                        .and_then(|s| s.attr("w:val"))
                    {
                        let _ = write!(s, "[{style}]");
                    }
                    line(c, &mut s);
                    let end = marks(props.and_then(|p| p.child("w:rPr")));
                    if !end.is_empty() {
                        s.push('¶');
                        s.push_str(&end);
                    }
                    out.push(s);
                }
                "w:tbl" => {
                    let rows: Vec<String> = c
                        .descendants("w:tr")
                        .iter()
                        .map(|r| {
                            let cells: Vec<String> = r
                                .elements()
                                .filter(|c| c.name == "w:tc")
                                .map(|c| {
                                    let mut out = Vec::new();
                                    text(c, &mut out);
                                    out.join("/")
                                })
                                .collect();
                            marks(r.child("w:trPr")) + &cells.join(" ; ")
                        })
                        .collect();
                    out.push(format!("#({})", rows.join(" | ")));
                }
                "w:sdt" => {
                    let mut inner = Vec::new();
                    text(c.child("w:sdtContent").unwrap(), &mut inner);
                    out.push(format!("<{}>", inner.join("\n")));
                }
                _ => {}
            }
        }
    }
    let p = Package::open(file);
    let mut out = Vec::new();
    text(p.document().child("w:body").unwrap(), &mut out);
    for name in p.parts.keys() {
        let kind = name.trim_start_matches("word/");
        if kind.starts_with("header") || kind.starts_with("footer") {
            out.push(kind.to_owned());
            text(&p.xml(name), &mut out);
        }
        if kind == "footnotes.xml" {
            for note in p
                .xml(name)
                .elements()
                .filter(|n| n.attr("w:type").is_none())
            {
                out.push("note".into());
                text(note, &mut out);
            }
        }
    }
    out.join("\n")
}

const OFFER: &str = r#"{"hieratic": 1, "lang": "en-GB", "page": {"footer": [["Footer Acme"]]}, "content": [
  {"type": "heading", "text": "Offer for Acme"},
  ["We deliver within ", {"type": "strong", "text": "two weeks"}, " after the order, to ",
   {"type": "link", "to": "https://example.org", "text": "Acme Ltd"}, {"type": "footnote", "content": "Acme is in Kiel."}, "."],
  "Remove me entirely.",
  {"type": "table", "header": [["Item", "Price"]], "rows": [["Desk", "320"], ["Chair", "90"], ["Lamp", "40"]]},
  ["Name: ", {"type": "control", "kind": "text", "tag": "cust", "value": "Acme"}],
  {"type": "quote", "content": "Last words."}]}"#;

const BY: &str = r#""track_changes": {"author": "Ada Lovelace", "date": "2026-12-19"}"#;

#[test]
fn every_kind_of_change_is_shown_as_tracked() {
    let base = made(OFFER);
    let changes = r#""changes": [
      {"replace": {"Acme": "Globex", "two weeks": "three weeks"}}, {"block": 3, "remove": true},
      {"table": 1, "row": 3, "cells": [null, "95"]}, {"table": 1, "row": 4, "remove": true},
      {"table": 1, "after_row": 2, "add": [["Shelf", "120"]]},
      {"after": 3, "content": [{"type": "heading", "level": 2, "text": "New part"},
        ["With a note", {"type": "footnote", "content": "New note."}], {"type": "table", "rows": [["n"]]}]},
      {"content": [{"type": "heading", "text": "The end"}, "Really."]}]"#;
    let tracked = edit(&base, &format!("{BY}, {changes}"));
    assert_eq!(
        shape(&tracked),
        "[Heading1]Offer for {-Acme}{+Globex}
We deliver within {-two}{+three} weeks after the order, to {-Acme}{+Globex} Ltd^.
{-Remove me entirely.}¶-
[Heading2]{+New part}¶+
{+With a note^}¶+
#(+{+n}¶+)
¶+
#(Item ; Price | Desk ; 320 | +{+Shelf}¶+ ; {+120}¶+ | Chair ; {-90}{+95} | -{-Lamp}¶- ; {-40}¶-)
Name: {-Acme}{+Globex}
[Quote]Last words.¶+
[Heading1]{+The end}¶+
{+Really.}
footer1.xml
[Footer]Footer {-Acme}{+Globex}
note
[FootnoteText] {-Acme}{+Globex} is in Kiel.
note
[FootnoteText] New note."
    );
    let p = Package::open(&tracked);
    let document = p.document();
    let mut ids = Vec::new();
    for name in ["w:ins", "w:del", "w:pPrChange"] {
        for mark in document.descendants(name) {
            assert_eq!(mark.attr("w:author"), Some("Ada Lovelace"));
            assert_eq!(mark.attr("w:date"), Some("2026-12-19T00:00:00Z"));
            ids.push(mark.attr("w:id").unwrap().to_owned());
        }
    }
    let all = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all);
    // Accepted it is what it would have been without tracking; rejected
    // it is what it was.
    let plain = edit(&base, changes);
    assert_eq!(shape(&settled(&tracked, "accept")), shape(&plain));
    assert_eq!(shape(&settled(&tracked, "reject")), shape(&base));
}

/// A file with changes by two people: the look of a text, a paragraph, a
/// table and a cell, a move, joined and split paragraphs.
fn by_hand() -> Vec<u8> {
    const BODY: &str = r#"
<w:p><w:r><w:t xml:space="preserve">look </w:t></w:r><w:r><w:rPr><w:b/><w:rPrChange w:id="1" w:author="Bob"><w:rPr><w:i/></w:rPr></w:rPrChange></w:rPr><w:t>bold</w:t></w:r></w:p>
<w:p><w:pPr><w:jc w:val="center"/><w:pPrChange w:id="2" w:author="Bob"><w:pPr><w:pStyle w:val="Heading1"/></w:pPr></w:pPrChange></w:pPr><w:r><w:t>para</w:t></w:r></w:p>
<w:moveFromRangeStart w:id="900" w:author="Eve" w:name="m"/><w:p><w:pPr><w:rPr><w:moveFrom w:id="3" w:author="Eve"/></w:rPr></w:pPr><w:moveFrom w:id="4" w:author="Eve"><w:r><w:t>moved</w:t></w:r></w:moveFrom></w:p><w:moveFromRangeEnd w:id="900"/>
<w:p><w:r><w:t>between</w:t></w:r></w:p>
<w:moveToRangeStart w:id="901" w:author="Eve" w:name="m"/><w:p><w:pPr><w:rPr><w:moveTo w:id="5" w:author="Eve"/></w:rPr></w:pPr><w:moveTo w:id="6" w:author="Eve"><w:r><w:t>moved</w:t></w:r></w:moveTo></w:p><w:moveToRangeEnd w:id="901"/>
<w:p><w:pPr><w:rPr><w:del w:id="7" w:author="Bob"/></w:rPr></w:pPr><w:r><w:t xml:space="preserve">first </w:t></w:r><w:del w:id="8" w:author="Bob"><w:r><w:delText>cut</w:delText></w:r></w:del></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p>
<w:p><w:pPr><w:rPr><w:ins w:id="9" w:author="Bob"/></w:rPr></w:pPr><w:r><w:t xml:space="preserve">split </w:t></w:r></w:p><w:p><w:r><w:t>was one</w:t></w:r></w:p>
<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:jc w:val="center"/><w:tblPrChange w:id="10" w:author="Bob"><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr></w:tblPrChange></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:shd w:val="clear" w:fill="FF0000"/><w:tcPrChange w:id="11" w:author="Bob"><w:tcPr/></w:tcPrChange></w:tcPr><w:p><w:r><w:t>k</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:t xml:space="preserve">a </w:t></w:r><w:ins w:id="12" w:author="Bob"><w:r><w:t xml:space="preserve">in </w:t></w:r><w:del w:id="13" w:author="Eve"><w:r><w:delText xml:space="preserve">in-del </w:delText></w:r></w:del></w:ins><w:r><w:t>z</w:t></w:r></w:p>"#;
    let file = made(r#"{"hieratic": 1, "content": ["x"]}"#);
    let mut zip = ZipWriter::new();
    for entry in read(&file, ZipLimits::default()).unwrap() {
        let data = if entry.name == "word/document.xml" {
            let t = String::from_utf8(entry.data).unwrap();
            let start = t.find("<w:body>").unwrap() + "<w:body>".len();
            let end = t.rfind("<w:sectPr").unwrap();
            format!("{}{}{}", &t[..start], BODY.replace('\n', ""), &t[end..]).into_bytes()
        } else {
            entry.data
        };
        zip.add(&entry.name, &data).unwrap();
    }
    zip.finish().unwrap()
}

#[test]
fn the_changes_of_others_are_accepted_and_rejected() {
    let file = by_hand();
    let accepted = settled(&file, "accept");
    assert_eq!(
        shape(&accepted),
        "look bold\npara\nbetween\nmoved\nfirst second\nsplit \nwas one\n#(k)\na in z"
    );
    let rejected = settled(&file, "reject");
    assert_eq!(
        shape(&rejected),
        "look bold\n[Heading1]para\nmoved\nbetween\nfirst cut\nsecond\nsplit was one\n#(k)\na z"
    );
    for (bytes, bold, middle) in [(&accepted, 1, 2), (&rejected, 0, 0)] {
        let document = Package::open(bytes).document();
        assert_eq!(document.descendants("w:b").len(), bold);
        assert_eq!(document.descendants("w:i").len(), 1 - bold);
        assert_eq!(document.descendants("w:jc").len(), middle);
        assert_eq!(document.descendants("w:shd").len(), bold);
        let mut text = String::new();
        document.write(&mut text);
        for left in ["Change", "w:ins", "w:del", "w:move", "w:author"] {
            assert!(!text.contains(left), "{left}");
        }
    }
    // Only those of one of the two, or in one block.
    let of = |rest: &str| shape(&edit(&file, &format!(r#""changes": [{{{rest}}}]"#)));
    assert_eq!(
        of(r#""accept": true, "author": "Eve""#),
        "look bold\npara\nbetween\nmoved\nfirst {-cut}¶-\nsecond\nsplit ¶+\nwas one\n#(k)\na {+in }z"
    );
    assert_eq!(
        of(r#""reject": true, "block": 6"#),
        "look bold\npara\nmoved\nbetween\nmoved\nfirst cut\nsecond\nsplit ¶+\nwas one\n#(k)\na {+in {-in-del }}z"
    );
    for (rest, piece) in [
        (
            r#""accept": true, "author": "Zoe""#,
            r#"by "Zoe" (the file has changes by "Bob", "Eve")"#,
        ),
        (
            r#""accept": true, "block": 4"#,
            "block 4 holds no tracked change",
        ),
        (r#""accept": true, "block": 99"#, "there is no block 99"),
        (r#""accept": false"#, "expected true"),
        (r#""accept": true, "text": "x""#, "does not go with"),
        (r#""author": "Bob""#, "needs a place"),
    ] {
        let found = try_edit(&file, &format!(r#""changes": [{{{rest}}}]"#)).unwrap_err();
        assert!(found.contains(piece), "{piece} in {found}");
    }
    // With nothing to accept a file is fine as it is.
    assert_eq!(shape(&settled(&accepted, "accept")), shape(&accepted));
}

#[test]
fn changes_come_after_what_is_settled_before() {
    let file = by_hand();
    let done = edit(
        &file,
        r#""track_changes": true, "changes": [{"accept": true}, {"replace": {"between": "amid"}}]"#,
    );
    assert_eq!(
        shape(&done),
        "look bold\npara\n{-between}{+amid}\nmoved\nfirst second\nsplit \nwas one\n#(k)\na in z"
    );
    let found = try_edit(
        &file,
        r#""track_changes": true, "changes": [{"replace": {"between": "amid"}}, {"accept": true}]"#,
    )
    .unwrap_err();
    assert!(found.contains("comes before"), "{found}");
    // In the text somebody else has added.
    let done = edit(
        &file,
        r#""track_changes": true, "changes": [{"replace": {"in ": "IN "}}]"#,
    );
    assert!(
        shape(&done).ends_with("\na {+{-in}}{+IN}{+ }{+{-in-del }}z"),
        "{}",
        shape(&done)
    );
    let found = hieratic::check(
        br#"{"hieratic": 1, "track_changes": {"author": "A"}, "content": []}"#,
        &hieratic::Limits::default(),
    );
    assert_eq!(found.len(), 1);
}

#[test]
fn what_goes_leaves_nothing_behind() {
    let file = made(
        r#"{"hieratic": 1, "content": [["a", {"type": "footnote", "content": "SECRET note"}],
          [{"type": "comment", "author": "O", "text": "b", "comment": "SECRET comment", "replies": [{"comment": "SECRET too"}]}], "c"]}"#,
    );
    let whole = |file: &[u8]| {
        Package::open(file)
            .parts
            .values()
            .any(|d| d.windows(6).any(|w| w == b"SECRET"))
    };
    assert!(whole(&file));
    let removed = r#""changes": [{"block": 1, "remove": true}, {"block": 2, "remove": true}]"#;
    assert!(!whole(&edit(&file, removed)));
    // Shown as tracked it can still come back.
    let tracked = edit(&file, &format!(r#""track_changes": true, {removed}"#));
    assert!(whole(&tracked));
    assert!(!whole(&settled(&tracked, "accept")));
    assert_eq!(shape(&settled(&tracked, "reject")), shape(&file));
}

#[test]
fn pictures_and_charts_go_with_the_text() {
    let chart = |name: &str| {
        format!(
            r#"{{"type": "chart", "kind": "column", "categories": ["a"], "series": [{{"name": "{name}", "values": [1]}}]}}"#
        )
    };
    let file = made(&format!(
        r#"{{"hieratic": 1, "content": [{}, ["x ", {{"type": "link", "to": "https://example.org", "text": "y"}}], {}]}}"#,
        chart("SECRET"),
        chart("kept")
    ));
    let names = |file: &[u8]| -> Vec<String> {
        let p = Package::open(file);
        let parts = p
            .parts
            .keys()
            .filter(|n| n.contains("chart") || n.contains("embeddings"));
        parts.cloned().collect()
    };
    let before = names(&file);
    let removed = r#""changes": [{"block": 1, "remove": true}, {"block": 2, "remove": true}]"#;
    let done = edit(&file, removed);
    let left = names(&done);
    assert_eq!(left.len() * 2, before.len(), "{before:?} {left:?}");
    let p = Package::open(&done);
    let rels = String::from_utf8(p.parts["word/_rels/document.xml.rels"].clone()).unwrap();
    assert!(
        !rels.contains("example.org") && !rels.contains("chart1.xml"),
        "{rels}"
    );
    assert!(rels.contains("chart2.xml"));
    let tracked = edit(&file, &format!(r#""track_changes": true, {removed}"#));
    assert_eq!(names(&tracked), before);
    assert_eq!(names(&settled(&tracked, "accept")), left);
    assert_eq!(names(&settled(&tracked, "reject")), before);
}

#[test]
fn a_checkbox_holds_what_its_sign_shows() {
    let file = made(
        r#"{"hieratic": 1, "content": [["a ", {"type": "control", "kind": "checkbox", "tag": "c"}]]}"#,
    );
    let tracked = edit(
        &file,
        r#""track_changes": true, "changes": [{"control": "c", "checked": true}]"#,
    );
    for (way, state, sign) in [("accept", "1", "a \u{2612}"), ("reject", "0", "a \u{2610}")] {
        let done = settled(&tracked, way);
        assert_eq!(shape(&done), sign);
        let document = Package::open(&done).document();
        assert_eq!(
            document.descendants("w14:checked")[0].attr("w14:val"),
            Some(state)
        );
    }
}

#[test]
fn inspect_tells_who_changed_what() {
    let found = hieratic::inspect(&by_hand(), &hieratic::Limits::default()).unwrap();
    let list = found["tracked_changes"].as_array().unwrap();
    let line = |i: usize| {
        format!(
            "{} {} {} {}",
            list[i]["block"], list[i]["author"], list[i]["change"], list[i]["text"]
        )
    };
    assert_eq!(line(0), r#"1 "Bob" "formatted" null"#);
    assert_eq!(line(2), r#"3 "Eve" "moved_away" "moved""#);
    assert_eq!(line(4), r#"6 "Bob" "deleted" "cut""#);
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Whatever is changed: accepted it is what it would be without tracking,
/// rejected it is what it was.
#[test]
fn accepting_and_rejecting_lead_to_the_two_texts() {
    const FILES: &[&str] = &[
        OFFER,
        r#"{"hieratic": 1, "content": [{"type": "table", "rows": [["a1", ["b1", "second"]], ["a2", "b2"]]}, "plain words here",
          {"type": "list", "items": ["one", "two", ["three", {"type": "list", "items": ["inner"]}]]},
          {"type": "paragraph", "label": "bm", "text": "MARKED"}, {"type": "control", "tag": "area", "content": ["in area", "second in area"]},
          ["tab", {"type": "tab"}, "and a ", {"type": "field", "name": "title"}, " field"], {"type": "table", "rows": [["x"], ["y"], ["z"]]}, "one two"]}"#,
        r#"{"hieratic": 1, "page": {"header": ["Top", {"type": "table", "rows": [["ha", "hb"], ["hc", "hd"]]}, "Under"]}, "content": ["P one", {"type": "table", "rows": [["t1"]]}, "keeps apart", {"type": "table", "rows": [["t2", ["x", "y"]]]},
          {"type": "figure", "kind": "table", "label": "f", "caption": "Cap", "content": {"type": "table", "rows": [["v"]]}}, ["See ", {"type": "ref", "to": "f"}, "."],
          {"type": "shape", "shape": "rect", "width": "60mm", "height": "20mm", "content": ["Box one text", "two"]}]}"#,
    ];
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    let mut done = 0;
    for round in 0..400 {
        let file = made(FILES[round % FILES.len()]);
        let mut steps: Vec<String> = Vec::new();
        for _ in 0..=r.below(5) {
            let block = r.below(9) + 1;
            let (table, row) = (r.below(2) + 1, r.below(4));
            let words = ["one", "two", "Acme", "t", "a ", "words", "x", "in"];
            let word = words[r.below(words.len())];
            let content = [
                r#"["new"]"#,
                r#"[{"type": "table", "rows": [["n", "m"]]}]"#,
                r#"[{"type": "heading", "text": "New H"}, ["with ", {"type": "strong", "text": "note"}, {"type": "footnote", "content": "fresh"}]]"#,
                "[]",
                r#"[{"type": "enum", "items": ["i", "j"]}, {"type": "table", "rows": [["n"]]}]"#,
            ][r.below(5)];
            steps.push(match r.below(14) {
                0 => format!(r#"{{"replace": {{"{word}": "other {word} one"}}}}"#),
                1 => format!(r#"{{"replace": {{"{word}": ""}}}}"#),
                2 => format!(r#"{{"block": {block}, "remove": true}}"#),
                3 => format!(r#"{{"block": {block}, "text": "quite another text"}}"#),
                4 => format!(r#"{{"block": {block}, "content": {content}}}"#),
                5 => format!(r#"{{"after": {}, "content": {content}}}"#, block - 1),
                6 => format!(r#"{{"content": {content}}}"#),
                7 => format!(
                    r#"{{"after": {block}, "add": ["added", {{"text": "like", "like": 1}}]}}"#
                ),
                8 => format!(
                    r#"{{"table": {table}, "row": {}, "remove": true}}"#,
                    row + 1
                ),
                9 => format!(r#"{{"table": {table}, "after_row": {row}, "add": [["r"], ["s"]]}}"#),
                10 => format!(
                    r#"{{"table": {table}, "row": {}, "cells": ["cell {word}"]}}"#,
                    row + 1
                ),
                11 => format!(
                    r#"{{"table": {table}, "row": {}, "cell": {}, "content": {content}}}"#,
                    row + 1,
                    r.below(2) + 1
                ),
                12 => [
                    r#"{"in": "header 1", "block": 1, "text": "head"}"#,
                    r#"{"in": "header 1", "after": 1, "content": ["head", {"type": "table", "rows": [["h"]]}]}"#,
                    r#"{"in": "header 1", "block": 2, "remove": true}"#,
                    r#"{"in": "header 1", "table": 1, "row": 1, "cell": 1, "content": ["a", "b"]}"#,
                ][r.below(4)]
                .to_owned(),
                _ => [
                    r#"{"bookmark": "bm", "text": "in the mark"}"#,
                    r#"{"bookmark": "bm", "content": ["a", "b"]}"#,
                    r#"{"control": "area", "content": [{"type": "table", "rows": [["q"]]}]}"#,
                    r#"{"control": "cust", "text": "Globex"}"#,
                ][r.below(4)]
                .to_owned(),
            });
        }
        let changes = format!(r#""changes": [{}]"#, steps.join(", "));
        let plain = try_edit(&file, &changes);
        let tracked = try_edit(&file, &format!(r#""track_changes": true, {changes}"#));
        let (plain, tracked) = match (plain, tracked) {
            (Ok(plain), Ok(tracked)) => (plain, tracked),
            (Err(a), Err(b)) => {
                assert_eq!(a, b);
                continue;
            }
            (a, b) => panic!("{changes}: {:?} {:?}", a.err(), b.err()),
        };
        done += 1;
        Package::open(&tracked).assert_sound();
        let say = || format!("{round}: {changes}\n{}", shape(&tracked));
        assert_eq!(
            shape(&settled(&tracked, "accept")),
            shape(&plain),
            "{}",
            say()
        );
        assert_eq!(
            shape(&settled(&tracked, "reject")),
            shape(&file),
            "{}",
            say()
        );
    }
    assert!(done > 100, "{done}");
}
