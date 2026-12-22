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
    // That Word fills in the numbers of pages is told of every good table of
    // contents (tests/told.rs) and is not looked at here.
    let paths = |rest: &str| -> Vec<String> {
        let told = warnings(rest).into_iter();
        told.filter(|w| !w.message.starts_with("has no page numbers until"))
            .map(|w| w.path)
            .collect()
    };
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
    for listed in [
        r#"{"type": "paragraph", "outline_level": 1, "text": "a"}"#,
        r#"{"type": "paragraph", "style": "heading1", "text": "a"}"#,
    ] {
        assert!(paths(&format!(r#""content": [{{"type": "toc"}}, {listed}]"#)).is_empty());
    }
    for unlisted in [r#""outlined": false"#, r#""level": 4"#] {
        let content = format!(
            r#""content": [{{"type": "toc"}}, {{"type": "heading", {unlisted}, "text": "a"}}]"#
        );
        assert_eq!(paths(&content), ["/content/0"]);
    }
    assert_eq!(
        paths(
            r#""page": {"number-align": "right", "numbering": "1", "footer": "x"}, "content": "a""#
        ),
        ["/page/number-align"]
    );
    // A section takes over what the document says, a cover does not.
    let section = |page: &str, more: &str, own: &str| {
        paths(&format!(
            r#""page": {{{page}}}, "content": [{{"type": "section"{more}, "page": {{{own}}}, "content": "a"}}, "b"]"#
        ))
    };
    let right = r#""numbering": "1", "number_align": "right""#;
    assert_eq!(
        section(r#""footer": "x""#, "", right),
        ["/content/0/page/number_align"]
    );
    let all = format!(r#""footer": "x", {right}"#);
    assert_eq!(
        section(&all, "", r#""numbering": "1""#),
        ["/page/number_align"]
    );
    let align = r#""number_align": "right""#;
    let cover = r#", "cover": true"#;
    assert_eq!(
        section(r#""numbering": "1""#, cover, align),
        ["/content/0/page/number_align"]
    );
    assert!(section(r#""numbering": "1""#, "", align).is_empty());
    assert!(section(r#""footer": "x""#, cover, right).is_empty());
    // Plain paragraphs can be listed, and a header is no text.
    assert!(
        paths(r#""styles": {"normal": {"outline_level": 1}}, "content": [{"type": "toc"}, "a"]"#)
            .is_empty()
    );
    assert_eq!(
        paths(
            r#""content": [{"type": "toc"}, {"type": "section", "page": {"header": {"type": "heading", "text": "a"}}, "content": "a"}]"#
        ),
        ["/content/0"]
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

// The twentieth review, 1
#[test]
fn a_section_is_named_in_either_spelling() {
    let rest =
        r#""content": [{"type": "section", "page": {"template-section": 1}, "content": "a"}]"#;
    assert!(all_heads(&on(headers(2, ""), rest).unwrap()).contains("head 1"));
}

// 2 and 3
#[test]
fn a_leader_goes_by_word_s_own_tab_where_others_are_about() {
    let dots = r#"{"type": "repeat", "content": "."}"#;
    let plain = format!(r#"["a", {dots}, "b"]"#);
    let cell = format!(
        r#"{{"type": "table", "columns": ["4cm"], "style": "T", "rows": [[[["a", {dots}, "b"]]]]}}"#
    );
    for (styles, content) in [
        ("", format!(r#"["Name:\tAda", {dots}, "b"]"#)),
        (r#""paragraph": {"tabs": [{"at": "3cm"}]}"#, plain.clone()),
        (r#""paragraph": {"align": "center"}"#, plain.clone()),
        (r#""T": {"kind": "table", "align": "center"}"#, cell.clone()),
        (
            r#""T": {"kind": "table", "table": {"odd": {"align": "center"}}}"#,
            cell.clone(),
        ),
        (
            r#""T": {"kind": "table", "table": {"first_column": {"dir": "rtl"}}}"#,
            cell.clone(),
        ),
        (
            r#""T": {"kind": "table", "extends": "U"}, "U": {"kind": "table", "align": "end"}"#,
            cell.clone(),
        ),
        (
            r#""T": {"kind": "table"}, "table": {"indent_end": "1cm"}"#,
            cell.clone(),
        ),
    ] {
        let json = format!(r#"{{"hieratic": 1, "styles": {{{styles}}}, "content": [{content}]}}"#);
        let p = common::render(&json);
        assert_eq!(p.document().descendants("w:ptab").len(), 1, "{json}");
    }
    let json = format!(
        r#"{{"hieratic": 1, "styles": {{"T": {{"kind": "table", "table": {{"odd": {{"bold": true}}}}}}, "Unused": {{"kind": "table", "align": "center"}}}}, "content": [{cell}]}}"#
    );
    assert!(
        common::render(&json)
            .document()
            .descendants("w:ptab")
            .is_empty()
    );
}

// 4
#[test]
fn the_table_grid_of_a_template_stays_in_force() {
    let p = on(
        headers(1, ""),
        r#""styles": {"T": {"kind": "table"}}, "content": [{"type": "table", "style": "T", "rows": [["a"]]}]"#,
    );
    let grid = |p: &Package| p.xml("word/styles.xml").clone();
    let styles = grid(&p.unwrap());
    let has = |name: &str| {
        styles
            .elements()
            .find(|e| e.child("w:name").and_then(|n| n.attr("w:val")) == Some(name))
            .cloned()
    };
    assert!(has("Table Grid").is_some());
    assert!(has("T").unwrap().child("w:pPr").is_none());
}

// Apple Pages: white text of a style on a background it does not know
#[test]
fn the_ground_of_coloured_text_stands_at_the_cell_as_well() {
    let fills = |look: &str, parts: &str, rest: &str| {
        let json = format!(
            r##"{{"hieratic": 1, "styles": {{"B": {{"kind": "table", "table": {{"header": {{"fill": "#112233"}}}}}}, "T": {{"kind": "table", "extends": "B", "table": {{{look}}}}}}},
            "content": [{{"type": "table", "style": "T", "header": [["a", "b"]], "rows": [["c", "d"], ["e", "f"]]{parts}{rest}}}]}}"##
        );
        let p = common::render(&json);
        let document = p.document();
        let cells = document.descendants("w:tc");
        let fill = |c: &&hieratic::xml::Element| {
            let shade = c.child("w:tcPr").and_then(|p| p.child("w:shd"));
            shade
                .and_then(|s| s.attr("w:fill"))
                .unwrap_or("-")
                .to_owned()
        };
        cells.iter().map(fill).collect::<Vec<_>>().join(" ")
    };
    let white = r##""header": {"color": "#ffffff"}"##;
    assert_eq!(fills(white, "", ""), "112233 112233 - - - -");
    // Text of the usual colour can be read without it.
    assert_eq!(fills(r#""header": {"bold": true}"#, "", ""), "- - - - - -");
    assert_eq!(
        fills(white, r#", "parts": {"header": false}"#, ""),
        "- - - - - -"
    );
    assert_eq!(
        fills(white, "", r##", "fill": {"header": "#445566"}"##),
        "445566 445566 - - - -"
    );
    let column = format!(r##"{white}, "first_column": {{"color": "#ffffff", "fill": "#778899"}}"##);
    assert_eq!(fills(&column, "", ""), "112233 112233 778899 - 778899 -");
}

// Found by fuzzing: messages that quoted the input as it is
#[test]
fn no_message_can_steer_a_terminal() {
    let esc = "\\u001b[31m";
    for json in [
        format!(r#""content": [["a", {{"type": "math", "tex": "\\p{esc}"}}]]"#),
        format!(r#""data": {{"a": 1}}, "content": "{{{{ a{esc} }}}}""#),
        format!(r#""content": [{{"type": "bibliography", "sources": "@book{{a, {esc} }}"}}]"#),
    ] {
        let json = format!("{{\"hieratic\": 1, {json}}}");
        let problems = hieratic::check(json.as_bytes(), &hieratic::Limits::default());
        assert!(!problems.is_empty(), "{json}");
        for p in problems {
            let text = p.to_string();
            assert!(!text.contains(hieratic::decode::steers), "{text:?}");
        }
    }
}
