//! What the nineteenth review found.

mod common;

use common::{Package, in_part, text_of};
use hieratic::{Files, Options, Problem};

const HDR: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

fn with(template: Vec<u8>) -> Options {
    let mut files = Files::new();
    files.insert("t", template);
    Options {
        files,
        ..Options::default()
    }
}

/// A template of sections, each with a header of its own.
fn headers(count: usize, page: &str) -> Vec<u8> {
    let sections: Vec<String> = (1..=count)
        .map(|i| {
            format!(
                r#"{{"type": "section", "page": {{"header": "head {i}"{page}}}, "content": "x"}}"#
            )
        })
        .collect();
    let json = format!(r#"{{"hieratic": 1, "content": [{}]}}"#, sections.join(","));
    hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn on(template: Vec<u8>, rest: &str) -> Result<Package, hieratic::Error> {
    let json = format!(r#"{{"hieratic": 1, "template": "t", {rest}}}"#);
    let bytes = hieratic::render(json.as_bytes(), &with(template))?;
    let p = Package::open(&bytes);
    p.assert_sound();
    Ok(p)
}

fn all_heads(p: &Package) -> String {
    p.parts
        .keys()
        .filter(|n| n.starts_with("word/header"))
        .map(|n| text_of(&p.xml(n)) + "|")
        .collect()
}

// 2
#[test]
fn copies_of_a_header_are_counted_at_once() {
    let big = format!(
        "<w:hdr {HDR}>{}</w:hdr>",
        "<w:p><w:r><w:t>a</w:t></w:r></w:p>".repeat(30_000)
    );
    let template = in_part(&headers(1, ""), "word/header1.xml", |_| big.clone());
    let sections: Vec<String> = (0..300)
        .map(|i| {
            format!(r#"{{"type": "section", "page": {{"watermark": "W{i}"}}, "content": "x"}}"#)
        })
        .collect();
    let start = std::time::Instant::now();
    let error = on(template, &format!("\"content\": [{}]", sections.join(",")))
        .err()
        .unwrap();
    assert!(error.to_string().contains("larger than"), "{error}");
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

// 3 and 10
#[test]
fn only_the_sections_that_are_used_are_read() {
    let many = headers(70, "");
    let cover = r#"{"type": "section", "cover": true, "page": {"template_section": 1}, "content": "c"}, "x""#;
    let p = on(many.clone(), &format!("\"content\": [{cover}]")).unwrap();
    assert_eq!(all_heads(&p).matches("head").count(), 2);
    let all: Vec<String> = (1..=70)
        .map(|i| {
            format!(r#"{{"type": "section", "page": {{"template_section": {i}}}, "content": "x"}}"#)
        })
        .collect();
    let error = on(many, &format!("\"content\": [{}]", all.join(",")))
        .err()
        .unwrap();
    assert!(
        error.to_string().contains("more than 60 headers"),
        "{error}"
    );
}

// 9
#[test]
fn a_section_of_the_template_keeps_its_first_page() {
    let section = r#"{"type": "section", "page": {"template_section": 1}, "content": "a"}"#;
    let rest = format!(
        r#""page": {{"first_header": "of the document"}}, "content": [{{"type": "section", "cover": true, "content": "c"}}, {section}]"#
    );
    let p = on(headers(2, ""), &rest).unwrap();
    assert!(
        !all_heads(&p).contains("of the document"),
        "{}",
        all_heads(&p)
    );
    assert!(all_heads(&p).contains("head 1"));
}

// 12 and the first of 14
#[test]
fn a_page_on_its_side_can_stand_up() {
    let side = || headers(2, r#", "landscape": true"#);
    for rest in [
        r#""page": {"landscape": false}, "content": ["a"]"#,
        r#""content": [{"type": "section", "page": {"template_section": 1, "landscape": false}, "content": "a"}]"#,
    ] {
        let p = on(side(), rest).unwrap();
        let size = p.document().descendants("w:pgSz")[0].clone();
        let side = |k| size.attr(k).unwrap().parse::<i32>().unwrap();
        assert!(side("w:w") < side("w:h"), "{rest}");
        assert!(size.attr("w:orient").is_none(), "{rest}");
    }
    let narrow = in_part(&headers(2, ""), "word/document.xml", |x| {
        x.replacen("w:w=\"11906\"", "w:w=\"2000\"", 1)
    });
    let rest =
        r#""content": [{"type": "section", "page": {"template_section": 1}, "content": "a"}]"#;
    let error = on(narrow, rest).err().unwrap();
    let problems = error.problems();
    assert_eq!(problems.len(), 1, "{error}");
    assert_eq!(problems[0].path, "/content/0/page/template_section");
}

// What other programs need to be told in so many words.
#[test]
fn a_table_style_says_what_it_builds_on() {
    let p = common::render(
        r##"{"hieratic": 1, "styles": {
          "Figures": {"kind": "table", "table": {"header": {"fill": "#0b5c7a"}}},
          "Loose": {"kind": "table", "extends": "Figures", "below": "3pt"}},
          "content": [{"type": "table", "style": "Loose", "header": [["a"]], "rows": [["b"]]}]}"##,
    );
    let styles = p.xml("word/styles.xml");
    let style = |name: &str| {
        let of = |e: &&hieratic::xml::Element| {
            e.child("w:name").and_then(|n| n.attr("w:val")) == Some(name)
        };
        styles.elements().find(of).unwrap().clone()
    };
    for (name, below) in [("Figures", "0"), ("Loose", "60")] {
        let style = style(name);
        let space = style.child("w:pPr").unwrap().child("w:spacing").unwrap();
        assert_eq!(space.attr("w:after"), Some(below), "{name}");
        assert_eq!(space.attr("w:line"), Some("240"), "{name}");
        let first = style
            .elements()
            .find(|e| e.attr("w:type") == Some("firstRow"))
            .unwrap();
        assert!(
            first.child("w:rPr").unwrap().child("w:b").is_some(),
            "{name}"
        );
    }
}

fn warnings(rest: &str) -> Vec<Problem> {
    let json = format!(r#"{{"hieratic": 1, {rest}}}"#);
    hieratic::examine(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn what_has_no_effect_is_told() {
    let paths =
        |rest: &str| -> Vec<String> { warnings(rest).into_iter().map(|w| w.path).collect() };
    let heading = r#""content": ["a", {"type": "h1", "numbered": true, "text": "b"}]"#;
    assert_eq!(paths(heading), ["/content/1/numbered"]);
    let styles = r#""styles": {"heading": {"numbering": "1.1"}}"#;
    assert!(paths(&format!("{styles}, {heading}")).is_empty());
    assert!(
        paths(r#""content": [{"type": "heading", "numbered": false, "text": "b"}]"#).is_empty()
    );
    assert_eq!(
        paths(r#""content": [{"type": "toc"}, "a"]"#),
        ["/content/0"]
    );
    assert!(paths(r#""content": [{"type": "toc"}, {"type": "heading", "text": "a"}]"#).is_empty());
    assert_eq!(
        paths(r#""page": {"number_align": "right", "column_gutter": "1cm"}, "content": ["a"]"#),
        ["/page/column_gutter", "/page/number_align"]
    );
    assert!(
        paths(
            r#""page": {"column_gutter": "1cm"}, "content": ["a", {"type": "section", "page": {"columns": 2}, "content": "b"}]"#
        )
        .is_empty()
    );
    // A template can number its headings.
    let template = |styles: &str| {
        let json = format!(r#"{{"hieratic": 1, {styles} "content": ["x"]}}"#);
        with(hieratic::render(json.as_bytes(), &Options::default()).unwrap())
    };
    let json = format!(r#"{{"hieratic": 1, "template": "t", {heading}}}"#);
    let told = |o: &Options| hieratic::examine(json.as_bytes(), o).unwrap().len();
    assert_eq!(told(&template("")), 1);
    assert_eq!(told(&template(&format!("{styles},"))), 0);
}
