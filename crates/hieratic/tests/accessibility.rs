//! The report on what keeps people from reading a file who do not see well.

mod common;

use common::in_part;
use hieratic::picture::solid_png;
use hieratic::{Files, Limits, Options};
use serde_json::Value;

const DOCUMENT: &str = "word/document.xml";
const ABOUT: &str = r#""hieratic": 1, "lang": "en", "info": {"title": "A test"}"#;

fn made(rest: &str) -> Vec<u8> {
    let mut files = Files::new();
    files.insert("a.png", solid_png(40, 20, [200, 0, 0, 255]));
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!("{{{ABOUT}, {rest}}}");
    hieratic::render(json.as_bytes(), &options).unwrap_or_else(|e| panic!("{e}"))
}

fn report(file: &[u8]) -> Vec<Value> {
    let found = hieratic::accessibility(file, &Limits::default()).unwrap_or_else(|e| panic!("{e}"));
    found.as_array().expect("a list").clone()
}

/// The findings in short: the kind, the place and the message.
fn short(file: &[u8]) -> Vec<String> {
    report(file)
        .iter()
        .map(|f| {
            let text = |k: &str| f[k].as_str().unwrap_or_default().to_owned();
            assert!(!text("hint").is_empty());
            let block = f.get("block").map_or(String::new(), |b| format!(" {b}"));
            format!("{}|{}{block}|{}", text("kind"), text("in"), text("message"))
        })
        .collect()
}

fn expect(rest: &str, wanted: &[&str]) {
    assert_eq!(short(&made(rest)), wanted, "{rest}");
}

#[test]
fn a_good_document_has_no_findings() {
    expect(
        r#""content": [
            {"type": "heading", "text": "One"}, {"type": "heading", "level": 2, "text": "Two"},
            {"type": "heading", "text": "Three"},
            {"type": "image", "src": "a.png", "alt": "A red field"},
            {"type": "image", "src": "a.png", "decorative": true},
            {"type": "table", "header": [["a", "b"]], "rows": [["1", "2"]]},
            [{"type": "link", "to": "https://example.com/", "text": "The prices of 2026"}],
            [{"type": "span", "color": "red", "size": 30, "text": "Big"}]
        ]"#,
        &[],
    );
}

#[test]
fn title_and_language() {
    let file = hieratic::render(br#"{"hieratic": 1, "content": ["a"]}"#, &Options::default())
        .expect("a file");
    let file = in_part(&file, "word/styles.xml", |s| {
        let start = s.find("<w:lang ").expect("a language");
        let end = start + s[start..].find("/>").expect("its end") + 2;
        format!("{}{}", &s[..start], &s[end..])
    });
    let found = short(&file);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with("title|document|"));
    assert!(found[1].starts_with("language|document|"));
}

#[test]
fn headings() {
    expect(
        r#""content": [{"type": "heading", "level": 2, "text": "Early"},
            {"type": "heading", "text": "One"}, {"type": "heading", "level": 3, "text": "Deep"}]"#,
        &[
            "heading|document 1|the heading \"Early\" of level 2 is the first one",
            "heading|document 3|the heading \"Deep\" of level 3 follows one of level 1",
        ],
    );
    let file = in_part(
        &made(r#""content": [{"type": "heading", "text": "Gone"}]"#),
        DOCUMENT,
        |s| s.replace("Gone", ""),
    );
    assert_eq!(
        short(&file),
        ["heading|document 1|a heading of level 1 is empty"]
    );
    let long = vec!["\"Words\""; 26].join(", ");
    expect(
        &format!("\"content\": [{long}]"),
        &["heading|document|a text of 26 paragraphs has no headings"],
    );
    let short_one = vec!["\"Words\""; 25].join(", ");
    expect(&format!("\"content\": [{short_one}]"), &[]);
}

#[test]
fn pictures_and_drawings() {
    expect(
        r#""page": {"header": [{"type": "image", "src": "a.png"}]}, "content": [
            ["In a line ", {"type": "image", "src": "a.png"}],
            {"type": "table", "header": [["a", "b"]], "rows": [[[{"type": "image", "src": "a.png"}], "2"]]},
            {"type": "rect", "width": 50, "height": 20},
            {"type": "rect", "width": 90, "height": 40, "content": "It speaks"},
            {"type": "rect", "width": 50, "height": 20, "decorative": true}
        ]"#,
        &[
            "picture|document 1|the picture \"Picture 2\" has no description",
            "picture|document 2|the picture \"Picture 3\" has no description",
            "picture|document 3|the drawing \"Shape 4\" has no description",
            "picture|header 1 1|the picture \"Picture 1\" has no description",
        ],
    );
}

#[test]
fn tables() {
    expect(
        r#""content": [{"type": "table", "rows": [["a", "b"], ["1", "2"]]},
            {"type": "table", "rows": [["a", "b"]]},
            {"type": "table", "rows": [["a"], ["b"]]}]"#,
        &["table|document 1|a table does not say which row is its header"],
    );
}

#[test]
fn links() {
    expect(
        r#""content": [[{"type": "link", "to": "https://example.com/", "text": "Click here."}],
            [{"type": "link", "to": "https://example.com/", "text": "hier"}],
            [{"type": "link", "to": "https://example.com/", "text": "Heron"}],
            [{"type": "link", "to": "https://example.com/", "text": [{"type": "math", "tex": "x^2"}]}]]"#,
        &[
            "link|document 1|a link is called \"Click here.\"",
            "link|document 2|a link is called \"hier\"",
        ],
    );
    let file = in_part(
        &made(
            r#""content": [[{"type": "link", "to": "https://example.com/", "text": "Heron"}, " a"]]"#,
        ),
        DOCUMENT,
        |s| s.replace("Heron", ""),
    );
    assert_eq!(short(&file), ["link|document 1|a link has no text"]);
}

#[test]
fn contrast() {
    // Said once, whatever the number of places; large letters need less.
    expect(
        r##""content": [
            [{"type": "span", "color": "#808080", "text": "Pale"}],
            [{"type": "span", "color": "#808080", "text": "Again"}],
            [{"type": "span", "color": "#808080", "size": 20, "text": "Large"}],
            [{"type": "span", "color": "#767676", "text": "Enough"}],
            {"type": "table", "header": [["a", "b"]], "rows": [
                [{"fill": "#202020", "content": [[{"type": "span", "color": "white", "text": "Light"}]]}, "2"],
                [{"fill": "#e0e0e0", "content": [[{"type": "span", "color": "white", "text": "Lost"}]]}, "2"]]}
        ]"##,
        &[
            "contrast|document 1|the letters of \"Pale\" are hard to tell from what is behind them: #808080 on #FFFFFF has a contrast of 3.94",
            "contrast|document 5|the letters of \"Lost\" are hard to tell from what is behind them: #FFFFFF on #E0E0E0 has a contrast of 1.32",
        ],
    );
}

#[test]
fn what_is_deleted_is_not_read() {
    let file = in_part(
        &made(
            r#""content": [[{"type": "link", "to": "https://example.com/", "text": "here"}, " a"], "b"]"#,
        ),
        DOCUMENT,
        |s| {
            let start = s.find("<w:hyperlink").expect("a link");
            let end = s.find("</w:hyperlink>").expect("its end") + "</w:hyperlink>".len();
            format!(
                "{}<w:del w:id=\"900\" w:author=\"A\">{}</w:del>{}",
                &s[..start],
                &s[start..end],
                &s[end..]
            )
        },
    );
    assert_eq!(short(&file), [""; 0]);
}

#[test]
fn many_findings_and_circles_of_styles_end() {
    let links = vec![r#"[{"type": "link", "to": "https://example.com/", "text": "here"}]"#; 700];
    let file = made(&format!(
        r#""content": [{{"type": "heading", "text": "A"}}, {}]"#,
        links.join(", ")
    ));
    assert_eq!(report(&file).len(), 500);
    let file = in_part(&file, "word/styles.xml", |s| {
        s.replace(
            "</w:styles>",
            r#"<w:style w:type="paragraph" w:styleId="X1"><w:basedOn w:val="X2"/></w:style><w:style w:type="paragraph" w:styleId="X2"><w:basedOn w:val="X1"/></w:style></w:styles>"#,
        )
    });
    let file = in_part(&file, DOCUMENT, |s| s.replace("\"Heading1\"", "\"X1\""));
    assert_eq!(report(&file).len(), 500);
    assert!(hieratic::accessibility(b"no file", &Limits::default()).is_err());
}
