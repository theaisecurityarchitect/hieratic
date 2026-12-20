//! Tables of contents, the index, sections and literature that new content
//! brings into a file, and those the file has.

mod common;

use common::{Package, text_of};
use hieratic::xml::Element;
use hieratic::{Files, Options};

const BASE: &str = r##"{"hieratic": 1, "lang": "en-GB", "info": {"custom": {"Project": "Atlas"}},
  "page": {"header": "Head of the file"},
  "styles": {"heading": {"numbering": "1.1"}},
  "content": [
    {"type": "toc", "title": "Contents"},
    {"type": "heading", "level": 1, "text": "First"},
    ["For ", {"type": "control", "bind": "client.name", "value": "North"}, "."],
    {"type": "paragraph", "label": "due", "text": "Fourteen days."},
    {"type": "heading", "level": 1, "text": "Last"},
    ["Old ", {"type": "cite", "to": "a"}, {"type": "index_entry", "text": "Server"}],
    {"type": "bibliography", "level": 2, "sources": ["@book{a, title={Old}, author={Otto Alt}, year=1999}"]},
    {"type": "section", "page": {"header": "Head of the end"}, "content": ["The end."]}]}"##;

const NEW: &str = r#"{"after": "FIRST", "content": [
    {"type": "heading", "level": 2, "text": "New part"},
    ["Of ", {"type": "control", "bind": "client.name"}, ", ",
     {"type": "field", "name": "property", "property": "project"}, ", ",
     {"type": "ref", "to": "due"}, " ", {"type": "cite", "to": "k"},
     {"type": "index_entry", "text": "Database"}],
    {"type": "section", "page": {"landscape": true, "header": "Wide"},
     "content": [{"type": "heading", "level": 2, "text": "Wide part"}]},
    "Back again."]},
  {"content": [{"type": "toc", "title": "Once more"}, {"type": "index"},
    {"type": "bibliography", "sources": ["@book{k, title={New}, author={Ada New}, year=2001}"]}]}"#;

fn base() -> Vec<u8> {
    hieratic::render(BASE.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn edit(file: Vec<u8>, rest: &str) -> Vec<u8> {
    let mut files = Files::new();
    files.insert("f.docx", file);
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options).unwrap_or_else(|e| panic!("{e}"))
}

fn changes() -> String {
    // Behind the paragraph with the label.
    let out = edit_place();
    format!("\"changes\": [{}]", NEW.replace("\"FIRST\"", &out))
}

/// The number of the block that holds "Fourteen days.".
fn edit_place() -> String {
    let p = Package::open(&base());
    let body = p.document().child("w:body").unwrap().clone();
    let mut all = Vec::new();
    blocks(&body, &mut all);
    let at = all.iter().position(|t| t == "Fourteen days.").unwrap();
    (at + 1).to_string()
}

fn blocks(e: &Element, out: &mut Vec<String>) {
    for c in e.elements() {
        match c.name.as_str() {
            "w:p" => out.push(text_of(c)),
            "w:tbl" => out.push("#".into()),
            _ => blocks(c, out),
        }
    }
}

fn texts(p: &Package) -> Vec<String> {
    let mut out = Vec::new();
    blocks(p.document().child("w:body").unwrap(), &mut out);
    out
}

/// The entries of the lists: the text of paragraphs in the styles of them.
fn entries(p: &Package) -> Vec<String> {
    let document = p.document();
    let of_list = |p: &&&Element| {
        let style = p.child("w:pPr").and_then(|p| p.child("w:pStyle"));
        let style = style.and_then(|s| s.attr("w:val")).unwrap_or_default();
        style.starts_with("TOC") && style != "TOCHeading"
    };
    let all = document.descendants("w:p");
    all.iter().filter(of_list).map(|p| text_of(p)).collect()
}

#[test]
fn lists_take_up_what_is_new() {
    let p = Package::open(&edit(base(), &changes()));
    p.assert_sound();
    let listed = entries(&p);
    let names = [
        "1 First",
        "1.1 New part",
        "1.2 Wide part",
        "2 Last",
        "Bibliography",
        "Bibliography",
    ];
    // The list the file had, and the new one.
    assert_eq!(listed.len(), 2 * names.len(), "{listed:?}");
    for (line, name) in listed.iter().zip(names.iter().chain(&names)) {
        assert!(line.starts_with(name), "{line} is not {name}: {listed:?}");
    }
    // Every entry leads to a bookmark that is there once.
    let document = p.document();
    let marks: Vec<_> = document
        .descendants("w:bookmarkStart")
        .iter()
        .filter_map(|b| b.attr("w:name").map(str::to_owned))
        .collect();
    for link in document.descendants("w:hyperlink") {
        let to = link.attr("w:anchor").unwrap();
        assert_eq!(marks.iter().filter(|m| *m == to).count(), 1, "{to}");
    }
    // Both terms, the new one first.
    let all = texts(&p);
    let at = |t: &str| {
        all.iter()
            .position(|b| b == t)
            .unwrap_or_else(|| panic!("{t}: {all:?}"))
    };
    assert!(at("Database") < at("Server"));
    // Nothing of the marks stays.
    assert!(!p.raw("word/document.xml").contains(" hieratic:"));
}

#[test]
fn content_knows_the_file_it_comes_into() {
    let p = Package::open(&edit(base(), &changes()));
    let all = texts(&p);
    // The value, the property, the words of the bookmark, and the number
    // behind the one of the file.
    assert!(
        all.iter()
            .any(|t| t.starts_with("Of North, Atlas, Fourteen days. [2]")),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|t| t.starts_with("[2]") && t.contains("New")),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|t| t.starts_with("[1]") && t.contains("Old")),
        "{all:?}"
    );
}

#[test]
fn a_new_section_leaves_the_others_as_they_are() {
    let p = Package::open(&edit(base(), &changes()));
    let document = p.document();
    let sections = document.descendants("w:sectPr");
    let wide: Vec<bool> = sections
        .iter()
        .map(|s| s.child("w:pgSz").unwrap().attr("w:orient") == Some("landscape"))
        .collect();
    assert_eq!(wide, [false, true, false, false]);
    let heads: Vec<&str> = sections
        .iter()
        .map(|s| {
            let head = s
                .elements()
                .find(|e| e.name == "w:headerReference")
                .unwrap();
            head.attr("r:id").unwrap()
        })
        .collect();
    assert_eq!(heads[0], heads[2]);
    assert!(heads[0] != heads[1] && heads[1] != heads[3] && heads[2] != heads[3]);
}

#[test]
fn rejecting_gives_the_old_lists_back() {
    let tracked = edit(base(), &format!("\"track_changes\": true, {}", changes()));
    let seen = Package::open(&tracked);
    assert!(entries(&seen).iter().any(|t| t.starts_with("1.1 New part")));
    let back = Package::open(&edit(tracked, r#""changes": [{"reject": true}]"#));
    assert_eq!(texts(&back), texts(&Package::open(&base())));
}

#[test]
fn notes_of_the_file_count_for_citations() {
    let file = hieratic::render(
        br#"{"hieratic": 1, "content": [
            ["One", {"type": "footnote", "content": "Old."}],
            "Two",
            ["Three", {"type": "footnote", "content": "Old."}],
            "Four"]}"#,
        &Options::default(),
    )
    .unwrap();
    // The change further down is given first.
    let out = edit(
        file,
        r#""changes": [
          {"after": 4, "content": [["C ", {"type": "cite", "to": "k"}], ["D ", {"type": "cite", "to": "k"}],
            {"type": "bibliography", "citation_style": "notes",
             "sources": ["@book{k, title={Book}, author={Ada New}, year=2001}"]}]},
          {"after": 1, "content": [["A ", {"type": "cite", "to": "k"}]]}]"#,
    );
    let p = Package::open(&out);
    let notes: Vec<String> = p
        .xml("word/footnotes.xml")
        .descendants("w:footnote")
        .iter()
        .map(|n| text_of(n).trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    let with = |t: &str| notes.iter().filter(|n| n.contains(t)).count();
    // In full where it stands first; "Ibid." only right behind another.
    assert_eq!(
        (with("2001"), with("Ibid"), with("New, Book")),
        (1, 1, 2),
        "{notes:?}"
    );
}

#[test]
fn a_section_at_the_end_goes_when_it_is_rejected() {
    let file = || {
        hieratic::render(
            br#"{"hieratic": 1, "content": ["A", "B"]}"#,
            &Options::default(),
        )
        .unwrap()
    };
    let wide = r#"{"content": {"type": "section", "page": {"landscape": true}, "content": ["S"]}}"#;
    for rest in [
        wide.to_owned(),
        r#"{"content": [{"type": "section", "content": ["S"]}, "Z"]}"#.to_owned(),
        r#"{"content": [{"type": "toc"}, {"type": "section", "content": ["S"]}, {"type": "section", "content": ["T"]}]}"#.to_owned(),
    ] {
        let tracked = edit(file(), &format!(r#""track_changes": true, "changes": [{rest}]"#));
        let back = Package::open(&edit(tracked, r#""changes": [{"reject": true}]"#));
        assert_eq!(texts(&back), ["A", "B"], "{rest}");
        let document = back.document();
        let pages = document.descendants("w:pgSz");
        assert!(pages.len() == 1 && pages[0].attr("w:orient").is_none(), "{rest}");
    }
}

#[test]
fn a_heading_without_a_number_stays_without_one() {
    let p = Package::open(&edit(
        base(),
        &format!(
            r#""changes": [{{"after": {}, "content": [
            {{"type": "heading", "text": "Preface", "numbered": false}}, {{"type": "heading", "text": "Counted"}}]}}]"#,
            edit_place()
        ),
    ));
    let listed = entries(&p);
    assert!(
        listed.iter().any(|t| t.starts_with("Preface")),
        "{listed:?}"
    );
    assert!(
        listed.iter().any(|t| t.starts_with("2 Counted")),
        "{listed:?}"
    );
    assert!(listed.iter().any(|t| t.starts_with("3 Last")), "{listed:?}");
}
