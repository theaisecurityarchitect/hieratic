//! What is reported for documents that are wrong, and that every limit is
//! reached as an error and not as a crash.

mod common;

use common::problems;
use hieratic::{Error, Limits, Options};

fn doc(content: &str) -> String {
    format!("{{\"hieratic\": 1, \"content\": {content}}}")
}

fn one(json: &str) -> String {
    let p = problems(json);
    assert_eq!(p.len(), 1, "{p:#?}");
    p.into_iter().next().unwrap()
}

#[test]
fn not_json() {
    let e =
        hieratic::render(b"{\"hieratic\": 1,\n \"content\": [}", &Options::default()).unwrap_err();
    match e {
        Error::Json { line, column, .. } => assert_eq!((line, column), (2, 14)),
        other => panic!("{other}"),
    }
    assert!(hieratic::render(b"", &Options::default()).is_err());
    assert!(hieratic::render(b"\xff\xfe", &Options::default()).is_err());
}

#[test]
fn the_document_itself() {
    assert_eq!(
        one("[]"),
        "(document): expected a document: an object with \"hieratic\" and \"content\", found an array"
    );
    let p = problems("{}");
    assert_eq!(
        p,
        [
            "(document): Document needs the property \"hieratic\"",
            "(document): Document needs the property \"content\" (give the content as \"content\": […], or name a file to change with \"edit\")"
        ]
    );
    assert_eq!(
        one(r#"{"hieratic": 2, "content": []}"#),
        "/hieratic: this build reads version 1 of the format (write \"hieratic\": 1)"
    );
}

#[test]
fn unknown_words_come_with_a_suggestion() {
    let p = one(&doc(r#"[{"type": "paragraf", "text": "x"}]"#));
    assert!(
        p.starts_with(
            "/content/0/type: there is no element \"paragraf\" (did you mean \"paragraph\"? allowed: paragraph, heading, list, enum, table,"
        ),
        "{p}"
    );
    let p = one(&doc(r#"[{"type": "paragraph", "txt": "x"}]"#));
    assert!(
        p.starts_with("/content/0/txt: unknown property \"txt\" in Par (did you mean \"text\"?"),
        "{p}"
    );
    let p = one(&doc(
        r#"[{"type": "paragraph", "text": "x", "align": "middle"}]"#,
    ));
    assert!(
        p.starts_with(
            "/content/0/align: \"middle\" is not allowed here (allowed: start, left, center"
        ),
        "{p}"
    );
    let p = one(&doc(
        r#"[{"type": "paragraph", "text": "x", "color": "blu"}]"#,
    ));
    assert!(
        p.starts_with("/content/0/color: \"blu\" is not a colour (did you mean \"blue\"?"),
        "{p}"
    );
    assert_eq!(
        one(&doc(r#"[{"text": "x"}]"#)),
        "/content/0: an element needs the property \"type\" (write for example {\"type\": \"paragraph\", \"text\": \"…\"})"
    );
    // A hyphen may stand for an underscore.
    assert!(
        problems(&doc(
            r#"[{"type": "paragraph", "text": "x", "first-line-indent": "1cm"}]"#
        ))
        .is_empty()
    );
}

#[test]
fn values_out_of_range() {
    for (json, start) in [
        (
            r#"[{"type": "paragraph", "text": "x", "size": "12em"}]"#,
            "/content/0/size: the unit \"em\" cannot be used",
        ),
        (
            r#"[{"type": "paragraph", "text": "x", "size": "-3pt"}]"#,
            "/content/0/size: this length cannot be negative",
        ),
        (
            r#"[{"type": "paragraph", "text": "x", "indent": "99999cm"}]"#,
            "/content/0/indent: the length is too large",
        ),
        (
            r#"[{"type": "paragraph", "text": "x", "indent": 1e300}]"#,
            "/content/0/indent: the length is too large",
        ),
        (
            r#"[{"type": "paragraph", "text": "x", "line_spacing": 99}]"#,
            "/content/0/line_spacing: a line spacing as a number",
        ),
        (
            r#"[{"type": "paragraph", "text": "x", "lang": "English!"}]"#,
            "/content/0/lang: \"English!\" is not a language tag",
        ),
        (
            r#"[{"type": "paragraph", "text": "x", "font": ""}]"#,
            "/content/0/font: the name of a font has 1 to 64 characters",
        ),
        (
            r#"[{"type": "paragraph", "text": "x", "first_line_indent": 5, "hanging_indent": 5}]"#,
            "/content/0: a paragraph has a first line indent or a hanging indent, not both",
        ),
        (
            r#"[{"type": "heading", "text": "x", "level": 10}]"#,
            "/content/0/level: the level of a heading is a number from 1 to 9",
        ),
        (
            r#"[{"type": "enum", "items": ["x"], "numbering": "none"}]"#,
            "/content/0/numbering: a numbering pattern needs a counting sign",
        ),
        (
            r#"[{"type": "toc", "depth": 0}]"#,
            "/content/0/depth: a table of contents lists 1 to 9 levels",
        ),
        (
            r#"[{"type": "paragraph", "text": true}]"#,
            "/content/0/text: expected text, found the boolean true",
        ),
        (
            r#"[{"type": "paragraph", "text": [{"type": "table", "rows": [["x"]]}]}]"#,
            "/content/0/text/0: a table cannot stand inside a line of text",
        ),
    ] {
        let p = one(&doc(json));
        assert!(p.starts_with(start), "{p}\n  for {json}");
    }
}

#[test]
fn links_are_checked() {
    for bad in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "\\\\\\\\host\\\\share",
        "https://a b",
        "ftp://x",
        "",
        "data:text/html,x",
    ] {
        let p = one(&doc(&format!(
            r#"[[{{"type": "link", "to": "{bad}", "text": "x"}}]]"#
        )));
        assert!(p.contains("cannot be the target of a link"), "{p}");
    }
    assert_eq!(
        one(&doc(
            r##"[{"type": "heading", "text": "h", "label": "intro"}, [{"type": "link", "to": "#intra", "text": "x"}]]"##
        )),
        "/content/1/0/to: there is no element with the label \"intra\" (did you mean \"intro\"? allowed: intro)"
    );
    let p = one(&doc(
        r#"[{"type": "heading", "text": "h", "label": "a"}, {"type": "heading", "text": "h", "label": "a"}]"#,
    ));
    assert_eq!(
        p,
        "/content/1/label: the label \"a\" is already used at /content/0/label (give every label its own name)"
    );
    let p = one(&doc(
        r#"[{"type": "heading", "text": "h", "label": "1 a"}]"#,
    ));
    assert!(
        p.starts_with("/content/0/label: \"1 a\" cannot be a label"),
        "{p}"
    );
}

#[test]
fn styles_are_checked() {
    let with_styles = |styles: &str, content: &str| {
        format!("{{\"hieratic\": 1, \"styles\": {styles}, \"content\": {content}}}")
    };
    let p = one(&with_styles(
        "{}",
        r#"[{"type": "paragraph", "style": "Fancy", "text": "x"}]"#,
    ));
    assert!(
        p.starts_with("/content/0/style: there is no style named \"Fancy\""),
        "{p}"
    );
    let p = one(&with_styles(
        r#"{"Shout": {"kind": "character"}}"#,
        r#"[{"type": "paragraph", "style": "Shout", "text": "x"}]"#,
    ));
    assert!(
        p.starts_with(
            "/content/0/style: \"Shout\" is a character style; a paragraph style is needed here"
        ),
        "{p}"
    );
    let p = problems(&with_styles(
        r#"{"A": {"extends": "B"}, "B": {"extends": "A"}}"#,
        "[]",
    ));
    assert_eq!(p.len(), 2, "both styles of the circle are named");
    assert!(
        p[0].starts_with("/styles/A/extends: the style extends itself"),
        "{p:?}"
    );
    let p = one(&with_styles(r#"{"A": {"extends": "Nope"}}"#, "[]"));
    assert!(
        p.starts_with("/styles/A/extends: there is no style named \"Nope\""),
        "{p}"
    );
    let p = one(&with_styles(r#"{"normal": {"numbering": "1."}}"#, "[]"));
    assert!(
        p.starts_with("/styles/normal/numbering: only the style \"heading\" has a numbering"),
        "{p}"
    );
    let p = one(&with_styles(r#"{"heading1": {"kind": "character"}}"#, "[]"));
    assert!(
        p.starts_with(
            "/styles/heading1/kind: the built-in style \"heading1\" is a paragraph style"
        ),
        "{p}"
    );
}

#[test]
fn text_among_blocks_is_not_guessed() {
    let p = one(&doc(r#"["a ", {"type": "strong", "text": "b"}, " c"]"#));
    assert!(
        p.starts_with(
            "/content/1: this element is a piece of text, but stands where a block is expected"
        ),
        "{p}"
    );
    assert!(p.contains("[[\"text \", {…}, \" more\"]]"));
    // On its own, or in a nested array, it is fine.
    assert!(problems(&doc(r#"{"type": "strong", "text": "b"}"#)).is_empty());
    assert!(problems(&doc(r#"[["a ", {"type": "strong", "text": "b"}]]"#)).is_empty());
}

#[test]
fn tables_are_checked() {
    let p = one(&doc(
        r#"[{"type": "table", "columns": 2, "rows": [["a", "b", "c"]]}]"#,
    ));
    assert_eq!(
        p,
        "/content/0/rows/0/2: this cell does not fit: the row is full after 2 columns (add a column to \"columns\", or remove the cell)"
    );
    let p = one(&doc(
        r#"[{"type": "table", "rows": [[{"content": "a", "rowspan": 3}], ["b"]]}]"#,
    ));
    assert!(
        p.starts_with("/content/0/rows/0/0/rowspan: the cell spans 3 rows, but only 2 are left"),
        "{p}"
    );
    let p = one(&doc(
        r#"[{"type": "table", "header": [[{"content": "a", "rowspan": 2}]], "rows": [["b"]]}]"#,
    ));
    assert!(p.starts_with("/content/0/header/0/0/rowspan"), "{p}");
    let p = one(&doc(r#"[{"type": "table"}]"#));
    assert!(
        p.starts_with("/content/0: a table needs at least one row"),
        "{p}"
    );
    let p = one(&doc(
        r#"[{"type": "table", "columns": 64, "rows": [["a"]]}]"#,
    ));
    assert!(
        p.starts_with("/content/0/columns: a table has 1 to 63 columns"),
        "{p}"
    );
    let p = one(&doc(
        r#"[{"type": "table", "rows": [[{"content": "a", "colspan": 0}]]}]"#,
    ));
    assert!(
        p.starts_with("/content/0/rows/0/0/colspan: a cell spans 1 to 63 columns"),
        "{p}"
    );
}

#[test]
fn pages_and_sections_are_checked() {
    let page = |page: &str| format!("{{\"hieratic\": 1, \"page\": {page}, \"content\": []}}");
    assert!(
        one(&page(r#"{"paper": "a44"}"#))
            .starts_with("/page/paper: \"a44\" is not a paper size (did you mean \"a4\"?")
    );
    assert!(
        one(&page(r#"{"margin": "12cm"}"#))
            .starts_with("/page/margin: the margins leave less than half an inch")
    );
    assert!(
        one(&page(r#"{"width": "1mm"}"#))
            .starts_with("/page: a page is from 0.1 in to 22 in wide and high")
    );
    assert!(
        one(&page(r#"{"columns": 46}"#)).starts_with("/page/columns: a page has 1 to 45 columns")
    );
    assert!(
        one(&page(r#"{"numbering": "x"}"#))
            .starts_with("/page/numbering: \"x\" is not a page numbering")
    );
    let p = one(&doc(
        r#"[{"type": "quote", "content": [{"type": "section", "content": []}]}]"#,
    ));
    assert!(
        p.starts_with("/content/0/content/0: a section stands at the top level of the content"),
        "{p}"
    );
    let p = one(&doc(
        r#"[{"type": "section", "page": {"margin": "14cm"}, "content": []}]"#,
    ));
    assert!(
        p.starts_with("/content/0/page/margin: the margins leave less than half an inch"),
        "{p}"
    );
}

#[test]
fn many_problems_are_cut_off() {
    let bad: Vec<String> = (0..300).map(|_| r#"{"type": "nope"}"#.to_owned()).collect();
    let p = problems(&doc(&format!("[{}]", bad.join(","))));
    assert_eq!(p.len(), 101);
    assert_eq!(p[100], "(document): 200 more problems are not shown");
}

// ---------------------------------------------------------------------------
// Limits
// ---------------------------------------------------------------------------

fn render_with(json: &str, limits: Limits) -> Result<Vec<u8>, Error> {
    hieratic::render(
        json.as_bytes(),
        &Options {
            limits,
            ..Options::default()
        },
    )
}

#[test]
fn limit_input_size() {
    let json = doc("[\"0123456789\"]");
    let limits = Limits {
        max_input_bytes: json.len() - 1,
        ..Limits::default()
    };
    assert_eq!(
        render_with(&json, limits),
        Err(Error::TooLarge {
            limit: json.len() - 1
        })
    );
    let limits = Limits {
        max_input_bytes: json.len(),
        ..Limits::default()
    };
    assert!(render_with(&json, limits).is_ok());
}

#[test]
fn limit_depth() {
    let mut json = String::from("\"x\"");
    for _ in 0..5 {
        json = format!("{{\"type\": \"quote\", \"content\": [{json}]}}");
    }
    let json = doc(&format!("[{json}]"));
    assert!(
        render_with(
            &json,
            Limits {
                max_depth: 5,
                ..Limits::default()
            }
        )
        .is_ok()
    );
    let e = render_with(
        &json,
        Limits {
            max_depth: 4,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("elements are nested deeper than 4 levels (flatten the document)"),
        "{e}"
    );
    // Far beyond every limit: an error from the JSON reader, not a crash.
    let deep = "[".repeat(100_000);
    assert!(render_with(&deep, Limits::default()).is_err());
    let deep = doc(&format!("{}{}", "[".repeat(100), "]".repeat(100)));
    assert!(render_with(&deep, Limits::default()).is_err());
}

#[test]
fn limit_elements() {
    let json = doc("[\"a\", \"b\", \"c\"]");
    assert!(
        render_with(
            &json,
            Limits {
                max_elements: 3,
                ..Limits::default()
            }
        )
        .is_ok()
    );
    let e = render_with(
        &json,
        Limits {
            max_elements: 2,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("the document has more than 2 elements (split the document)"),
        "{e}"
    );
    // Cells that only fill up a table count too: 3 rows of 63 columns.
    let wide = doc(r#"[{"type": "table", "columns": 63, "rows": [["a"], ["b"], ["c"]]}]"#);
    assert!(
        render_with(
            &wide,
            Limits {
                max_elements: 100,
                ..Limits::default()
            }
        )
        .is_err()
    );
    assert!(
        render_with(
            &wide,
            Limits {
                max_elements: 200,
                ..Limits::default()
            }
        )
        .is_ok()
    );
}

#[test]
fn limit_output_size() {
    let json = doc("[\"a\"]");
    let e = render_with(
        &json,
        Limits {
            max_output_bytes: 1000,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert_eq!(
        e,
        Error::Limit("the file would be larger than 1000 bytes".into())
    );
}

#[test]
fn limit_time() {
    let items: Vec<&str> = std::iter::repeat_n("\"x\"", 2000).collect();
    let json = doc(&format!("[{}]", items.join(",")));
    let e = render_with(
        &json,
        Limits {
            max_millis: 0,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert!(
        matches!(&e, Error::Limit(m) if m.contains("takes longer than 0 ms")),
        "{e}"
    );
    assert!(render_with(&json, Limits::default()).is_ok());
}

#[test]
fn limit_sections_contents_and_styles() {
    let sections: Vec<&str> =
        std::iter::repeat_n(r#"{"type": "section", "content": []}"#, 1001).collect();
    let p = problems(&doc(&format!("[{}]", sections.join(","))));
    assert_eq!(p, ["/content/1000: a document has at most 1000 sections"]);
    let tocs: Vec<&str> = std::iter::repeat_n(r#"{"type": "toc"}"#, 18).collect();
    let p = problems(&doc(&format!("[{}]", tocs.join(","))));
    assert_eq!(
        p,
        ["/content/16: a document has at most 16 tables of contents"]
    );
    let styles: Vec<String> = (0..501).map(|i| format!("\"s{i}\": {{}}")).collect();
    let p = problems(&format!(
        "{{\"hieratic\": 1, \"styles\": {{{}}}, \"content\": []}}",
        styles.join(",")
    ));
    assert_eq!(p, ["/styles: a document defines at most 500 styles"]);
}

#[test]
fn many_small_lists_stay_small() {
    let lists: Vec<&str> =
        std::iter::repeat_n(r#"{"type": "enum", "items": ["x"]}"#, 5000).collect();
    let json = doc(&format!("[{}]", lists.join(",")));
    let bytes = render_with(&json, Limits::default()).unwrap();
    let p = common::Package::open(&bytes);
    p.assert_sound();
    let numbering = &p.parts["word/numbering.xml"];
    assert!(
        numbering.len() < 60 * json.len() / 10,
        "{} bytes of numbering for {} of input",
        numbering.len(),
        json.len()
    );
    assert_eq!(
        p.xml("word/numbering.xml")
            .elements()
            .filter(|e| e.name == "w:abstractNum")
            .count(),
        1
    );
}

#[test]
fn notes_have_their_place() {
    let nested = problems(
        r#"{"hieratic": 1, "content": [["a", {"type": "footnote", "text": ["x", {"type": "endnote", "text": "y"}]}]]}"#,
    );
    assert_eq!(nested.len(), 1, "{nested:?}");
    assert!(nested[0].contains("/content/0/1/text/1") && nested[0].contains("inside another note"));

    let margin = problems(
        r#"{"hieratic": 1, "page": {"first-footer": [["a", {"type": "footnote", "text": "x"}]]}, "content": []}"#,
    );
    assert_eq!(margin.len(), 1, "{margin:?}");
    assert!(margin[0].contains("header or a footer"));

    let empty = problems(r#"{"hieratic": 1, "content": [["a", {"type": "footnote"}]]}"#);
    assert!(empty[0].contains("needs text"), "{empty:?}");

    let setup = problems(
        r#"{"hieratic": 1, "footnotes": {"position": "document_end", "start": 0}, "endnotes": {"restart": "page", "numbering": "x"}, "content": []}"#,
    );
    assert_eq!(setup.len(), 4, "{setup:?}");
}
