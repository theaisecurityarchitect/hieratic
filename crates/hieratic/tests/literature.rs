//! Citations and the list of works in a document.

mod common;

use common::{Package, problems, render_content, text_of};

const KNUTH: &str = r#"{"key": "tex", "type": "book", "title": "The TeXbook", "author": "Donald E. Knuth", "publisher": "Addison-Wesley", "issued": "1984", "URL": "https://example.org/tex"}"#;
const TURING: &str = r#""@article{num, title={On Numbers}, author={Turing, Alan M.}, year=1936, journal={Proceedings}, doi={10.1/x}}""#;

fn list(more: &str) -> String {
    format!(r#"{{"type": "bibliography", "sources": [{KNUTH}, {TURING}]{more}}}"#)
}

#[track_caller]
fn refused(content: &str, path: &str, piece: &str) {
    let found = problems(&format!(r#"{{"hieratic": 1, "content": {content}}}"#));
    assert!(
        found.len() == 1 && found[0].contains(path) && found[0].contains(piece),
        "expected only \"{path}\" with \"{piece}\" in {found:?}"
    );
}

fn with_files(content: &str, files: &[(&str, &str)]) -> Result<Package, String> {
    let mut all = hieratic::Files::new();
    for (name, text) in files {
        assert!(all.insert(*name, text.as_bytes().to_vec()));
    }
    let options = hieratic::Options {
        files: all,
        ..hieratic::Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "content": {content}}}"#);
    hieratic::render(json.as_bytes(), &options)
        .map(|bytes| {
            let p = Package::open(&bytes);
            p.assert_sound();
            p
        })
        .map_err(|e| e.to_string())
}

#[test]
fn citations_lead_to_the_list() {
    let p = render_content(&format!(
        r#"[{{"type": "toc"}},
            ["A ", {{"type": "cite", "to": "num", "locator": "3-4"}}, " b ", {{"type": "cite", "to": ["num", "tex"], "bold": true}}, "."],
            [{{"type": "link", "to": "https://example.org", "text": ["in a link ", {{"type": "cite", "to": "tex"}}]}}],
            {{"type": "table", "rows": [[[[{{"type": "cite", "to": "tex", "show": "prose"}}]]]]}},
            {}]"#,
        list(r#", "label": "works""#)
    ));
    let lines = p.paragraphs();
    assert!(
        lines.iter().any(|l| l == "A [1, pp.\u{a0}3–4] b [1, 2]."),
        "{lines:?}"
    );
    assert!(lines.iter().any(|l| l == "Knuth [2]"), "{lines:?}");
    // The title is a heading, and stands in the table of contents too.
    assert_eq!(
        lines.iter().filter(|l| l.contains("Bibliography")).count(),
        2,
        "{lines:?}"
    );
    let doc = p.document();
    let entries: Vec<_> = doc
        .descendants("w:p")
        .into_iter()
        .filter(|p| {
            p.descendants("w:pStyle")
                .first()
                .is_some_and(|s| s.attr("w:val") == Some("Bibliography"))
        })
        .collect();
    assert_eq!(entries.len(), 2);
    assert!(text_of(entries[0]).starts_with("[1]A. M. Turing."));
    assert_eq!(entries[0].descendants("w:bookmarkStart").len(), 1);
    // The address and its link are one, with the part in front of the number.
    let links: Vec<String> = entries
        .iter()
        .flat_map(|e| e.descendants("w:hyperlink"))
        .map(text_of)
        .collect();
    assert_eq!(links, ["https://doi.org/10.1/x", "https://example.org/tex"]);
    // No link stands in another.
    for link in doc.descendants("w:hyperlink") {
        assert!(
            link.elements()
                .all(|e| e.descendants("w:hyperlink").is_empty()),
            "a link in a link"
        );
    }
    // Word knows the works, so that more can be cited there.
    let works = p.xml("customXml/item1.xml");
    let tags: Vec<String> = works
        .descendants("b:Tag")
        .iter()
        .map(|t| t.text())
        .collect();
    assert_eq!(tags, ["tex", "num"]);
}

#[test]
fn a_style_for_notes_writes_footnotes() {
    let p = render_content(&format!(
        r#"[["One ", {{"type": "cite", "to": "tex"}}, ".", {{"type": "footnote", "text": ["A note; see ", {{"type": "cite", "to": "num"}}, "."]}}],
            [{{"type": "cite", "to": "tex", "show": "prose"}}, " wrote in ", {{"type": "cite", "to": "tex", "show": "year"}}, ".", {{"type": "cite", "to": "num", "show": "none"}}],
            {}]"#,
        list(r#", "citation_style": "notes", "title": """#)
    ));
    let lines = p.paragraphs();
    // The mark stands right at the word, and what belongs to the sentence
    // stays in it.
    assert!(lines.iter().any(|l| l == "One."), "{lines:?}");
    assert!(
        lines.iter().any(|l| l == "Knuth wrote in 1984."),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|l| l == "Bibliography"));
    let notes = p.xml("word/footnotes.xml");
    let notes: Vec<String> = notes
        .descendants("w:footnote")
        .iter()
        .map(|n| text_of(n).trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    assert_eq!(notes.len(), 3, "{notes:?}");
    assert!(notes[0].starts_with("Donald E. Knuth, The TeXbook") && notes[0].ends_with('.'));
    assert!(notes[1].starts_with("A note; see Alan M. Turing") && !notes[1].ends_with(".."));
    assert!(notes[2].starts_with("Knuth, The TeXbook"), "{notes:?}");
}

#[test]
fn sources_and_styles_come_from_files() {
    let style = hieratic::bib::STYLES
        .iter()
        .find(|(n, _)| *n == "author-date")
        .unwrap()
        .1;
    let files = [
        (
            "own.bib",
            "@book{a, title={Eins}, author={Anna von der Heide}, year=2011}",
        ),
        (
            "own.json",
            r#"[{"id": "b", "type": "book", "title": "Zwei", "author": [{"family": "Z"}], "issued": {"date-parts": [[2012]]}}]"#,
        ),
        ("own.csl", style),
    ];
    let content = r#"[[{"type": "cite", "to": ["a", "b"]}], {"type": "section", "page": {}, "content": [
        {"type": "bibliography", "sources": ["own.bib", "own.json"], "citation_style": "own.csl", "all": true}]}]"#;
    let p = with_files(content, &files).unwrap();
    let lines = p.paragraphs();
    assert!(
        lines.iter().any(|l| l == "(von der Heide, 2011; Z, 2012)"),
        "{lines:?}"
    );
    let missing = with_files(content, &files[..1]).err().unwrap();
    assert!(
        missing.contains("no citation style \"own.csl\""),
        "{missing}"
    );
}

#[test]
fn only_what_is_cited_is_listed() {
    let count = |more: &str| {
        let p = render_content(&format!(
            r#"[[{{"type": "cite", "to": "tex"}}], {}]"#,
            list(more)
        ));
        p.document()
            .descendants("w:pStyle")
            .iter()
            .filter(|s| s.attr("w:val") == Some("Bibliography"))
            .count()
    };
    assert_eq!(count(""), 1);
    assert_eq!(count(r#", "all": true"#), 2);
}

#[test]
fn mistakes_are_told() {
    refused(
        &format!(r#"[[{{"type": "cite", "to": "text"}}], {}]"#, list("")),
        "/content/0/0/to",
        "did you mean \"tex\"?",
    );
    refused(
        r#"[[{"type": "cite", "to": "tex"}]]"#,
        "/content/0/0/to",
        "no \"bibliography\"",
    );
    refused(
        &format!(r#"[{}, {}]"#, list(""), list("")),
        "/content/1",
        "one bibliography",
    );
    refused(
        &format!(r#"[{{"type": "quote", "text": [{}]}}]"#, list("")),
        "/content/0",
        "",
    );
    refused(
        &format!(r#"[{{"type": "table", "rows": [[[{}]]]}}]"#, list("")),
        "/content/0/rows/0/0",
        "stands in the content",
    );
    refused(
        &format!(r#"[{}]"#, list(r#", "level": 12"#)),
        "/content/0/level",
        "1 to 9",
    );
    refused(
        &format!(r#"[{}]"#, list(r#", "title": "", "label": "x""#)),
        "/content/0/label",
        "without a title",
    );
    refused(
        &format!(r#"[{}]"#, list(r#", "citation_style": "numerik""#)),
        "/content/0/citation_style",
        "numeric",
    );
    refused(
        &format!(r#"[{{"type": "bibliography", "sources": [{KNUTH}, {KNUTH}]}}]"#),
        "/content/0/sources/1",
        "more than one work",
    );
    refused(
        r#"[{"type": "bibliography", "sources": "none.bib"}]"#,
        "/content/0/sources",
        "no file named",
    );
    refused(
        &format!(
            r#"[[{{"type": "cite", "to": ["tex", "num"], "locator": "3"}}], {}]"#,
            list("")
        ),
        "/content/0/0",
        "belong to one work",
    );
    refused(
        &format!(r#"[[{{"type": "cite", "to": []}}], {}]"#, list("")),
        "/content/0/0/to",
        "names no work",
    );
    // Places that cannot hold a citation.
    let header = format!(
        r#"{{"hieratic": 1, "page": {{"header": [[{{"type": "cite", "to": "tex"}}]]}}, "content": [{}]}}"#,
        list("")
    );
    let found = problems(&header);
    assert!(found.len() == 1 && found[0].contains("header"), "{found:?}");
    let shape = |style: &str| {
        problems(&format!(
            r#"{{"hieratic": 1, "content": [{{"type": "shape", "shape": "rect", "width": "8cm", "height": "4cm", "content": [[{{"type": "cite", "to": "tex"}}]]}}, {}]}}"#,
            list(&format!(r#", "citation_style": "{style}""#))
        ))
    };
    assert_eq!(shape("numeric"), Vec::<String>::new());
    let found = shape("notes");
    assert!(found.len() == 1 && found[0].contains("shape"), "{found:?}");
    let found = problems(&format!(
        r#"{{"hieratic": 1, "content": [[{{"type": "deleted", "text": [{{"type": "cite", "to": "tex"}}]}}], {}]}}"#,
        list("")
    ));
    assert!(found[0].contains("text only"), "{found:?}");
}

#[test]
fn hostile_sources_do_no_harm() {
    // Addresses that run something never become links; signs that XML does
    // not allow never get into the file.
    let p = render_content(
        r#"[[{"type": "cite", "to": "a:b \"c\"", "prefix": "<x>", "suffix": "\\h & more"}],
            {"type": "bibliography", "sources": [
              {"key": "a:b \"c\"", "type": "webpage", "title": "<w:p/> ]]> \u0001\uffff", "author": "<A> & \"B\"", "issued": "2020", "URL": "javascript:alert(1)"},
              "@misc{z, title={T}, url={file:///etc/passwd}, year=2000}"], "all": true}]"#,
    );
    let rels = p.xml("word/_rels/document.xml.rels");
    assert!(
        rels.elements()
            .all(|r| !r.attr("Target").unwrap().contains(':')
                || r.attr("Target").unwrap().starts_with("https")),
    );
    // Broken files are told, not run into.
    for text in [
        "@book{",
        "@book{a, title={",
        "\u{0}\u{1}",
        "{\"id\":",
        "[[[[[[",
        "",
    ] {
        let content = r#"[{"type": "bibliography", "sources": "x.bib"}]"#;
        let _ = with_files(content, &[("x.bib", text)]);
    }
    for text in [
        "",
        "<",
        "<style/>",
        "<a><b></a>",
        "<!DOCTYPE x [<!ENTITY a \"b\">]><style>&a;</style>",
    ] {
        let content = format!("[{}]", list(r#", "citation_style": "x.csl""#));
        assert!(with_files(&content, &[("x.csl", text)]).is_err(), "{text}");
    }
}

#[test]
fn a_style_may_refer_to_another_one() {
    let own = r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0"><info><title>J</title><link href="http://www.zotero.org/styles/base" rel="independent-parent"/></info></style>"#;
    let base = hieratic::bib::STYLES
        .iter()
        .find(|(n, _)| *n == "author-date")
        .unwrap()
        .1;
    let content = format!(
        r#"[[{{"type": "cite", "to": "tex"}}], {}]"#,
        list(r#", "citation_style": "own.csl""#)
    );
    let p = with_files(&content, &[("own.csl", own), ("x/base.csl", base)]).unwrap();
    assert!(p.paragraphs().iter().any(|l| l == "(Knuth, 1984)"));
    let alone = with_files(&content, &[("own.csl", own)]).err().unwrap();
    assert!(alone.contains("base"), "{alone}");
    // One that leads back to itself ends with a message.
    let round = own.replace("styles/base", "styles/own");
    assert!(with_files(&content, &[("own.csl", &round)]).is_err());
}

#[test]
fn the_style_spaces_the_list() {
    let base = hieratic::bib::STYLES
        .iter()
        .find(|(n, _)| *n == "author-date")
        .unwrap()
        .1;
    let spaced = base.replacen(
        "<bibliography",
        r#"<bibliography entry-spacing="2" line-spacing="1.5""#,
        1,
    );
    let spaced = spaced.replacen(r#" entry-spacing="0""#, "", 1);
    let of = |more: &str| {
        let content = format!(
            "[{}]",
            list(&format!(
                r#", "all": true, "citation_style": "s.csl"{more}"#
            ))
        );
        with_files(&content, &[("s.csl", &spaced)])
            .unwrap()
            .raw("word/document.xml")
    };
    let xml = of("");
    assert!(xml.contains(r#"w:line="360""#), "{xml}");
    assert!(!xml.contains(r#"w:after="60""#));
    assert!(of(r#", "spacing": 3"#).contains(r#"w:after="60""#));
}

#[test]
fn formulas_in_titles_are_formulas() {
    let content = r#"[{"type": "bibliography", "all": true, "sources": [
        "@book{a, title={On $\\frac{a}{b}$ and \\(x^2\\) too}, year=2001}",
        {"key": "b", "type": "book", "title": "Where <math>\\sqrt{y}</math> is, <math>\\nonsense{</math>"}]}]"#;
    let p = render_content(content);
    let xml = p.raw("word/document.xml");
    for piece in ["<m:f>", "<m:sSup>", "<m:rad>"] {
        assert!(xml.contains(piece), "{piece} in {xml}");
    }
    assert!(!xml.contains("frac"), "{xml}");
    assert!(
        !xml.chars()
            .any(|c| c.is_control() && c != '\n' && c != '\r')
    );
}

#[test]
fn what_is_left_out_is_told() {
    let long = format!("@misc{{a, title={{T}}, note={{{}}}}}", "x".repeat(70_000));
    let mut files = hieratic::Files::new();
    assert!(files.insert("a.bib", long.into_bytes()));
    let options = hieratic::Options {
        files,
        ..hieratic::Options::default()
    };
    let json = r#"{"hieratic": 1, "content": [{"type": "bibliography", "all": true, "sources": ["a.bib"]}]}"#;
    let (_, warnings) = hieratic::render_and_warn(json.as_bytes(), &options).unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.path.contains("/sources/0") && w.message.contains("note")),
        "{:?}",
        warnings
    );
}
