//! The findings of the tenth review: literature, its numbers, and what it
//! takes from hostile sources.

mod common;

use common::{Package, problems, text_of};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

const WORKS: &str = r#"
    {"key": "a", "type": "book", "title": "Title A", "author": "Au AAA", "issued": "2000"},
    {"key": "b", "type": "book", "title": "Title B", "author": "Au BBB", "issued": "2001"}"#;

/// A style for notes that tells in which note a work was cited first.
const NOTES: &str = r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="note" version="1.0"><info><title>t</title></info>
<citation><layout suffix="." delimiter="; "><choose><if position="ibid"><text term="ibid"/></if><else-if position="subsequent"><text variable="title"/><text value=" see n. "/><text variable="first-reference-note-number"/></else-if><else><text variable="title"/></else></choose></layout></citation>
<bibliography><layout><text variable="title"/></layout></bibliography></style>"#;

fn rendered(json: &str, files: &[(&str, &str)]) -> Result<Package, String> {
    let mut all = hieratic::Files::new();
    for (name, text) in files {
        assert!(all.insert(*name, text.as_bytes().to_vec()));
    }
    let options = hieratic::Options {
        files: all,
        ..hieratic::Options::default()
    };
    hieratic::render(json.as_bytes(), &options)
        .map(|bytes| {
            let p = Package::open(&bytes);
            p.assert_sound();
            p
        })
        .map_err(|e| e.to_string())
}

/// A document with two works.
fn document(content: &str, style: &str, more: &str) -> Package {
    let json = format!(
        r#"{{"hieratic": 1, {more} "content": [{content},
            {{"type": "bibliography", "citation_style": "{style}", "sources": [{WORKS}]}}]}}"#
    );
    rendered(&json, &[("fn.csl", NOTES)]).unwrap_or_else(|e| panic!("{e}"))
}

fn footnotes(p: &Package) -> Vec<String> {
    p.xml("word/footnotes.xml")
        .descendants("w:footnote")
        .into_iter()
        .filter(|n| n.attr("w:type").is_none())
        .map(|n| text_of(n).trim().to_owned())
        .collect()
}

#[track_caller]
fn quick<T>(what: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = what();
    let took = start.elapsed();
    assert!(took < Duration::from_secs(20), "took {took:?}");
    out
}

// Tests run on threads of 2 MB, so an overflow would show here.
#[test]
fn a_deep_style_is_an_error_and_no_crash() {
    let mut macros = String::new();
    for i in 0..240 {
        let _ = write!(macros, r#"<macro name="m{i}">"#);
        macros.push_str(&r#"<names variable="editor"><substitute>"#.repeat(10));
        if i < 239 {
            let _ = write!(macros, r#"<text macro="m{}"/>"#, i + 1);
        } else {
            macros.push_str(r#"<text variable="title"/>"#);
        }
        macros.push_str(&"</substitute></names>".repeat(10));
        macros.push_str("</macro>");
    }
    let style = format!(
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0"><info><title>t</title></info>{macros}<citation><layout><text macro="m0"/></layout></citation><bibliography><layout><text variable="title"/></layout></bibliography></style>"#
    );
    let json = format!(
        r#"{{"hieratic": 1, "content": [[{{"type": "cite", "to": "a"}}],
            {{"type": "bibliography", "citation_style": "deep.csl", "sources": [{WORKS}]}}]}}"#
    );
    let found = rendered(&json, &[("deep.csl", &style)]).err().unwrap();
    assert!(found.contains("nested too deep"), "{found}");
}

#[test]
fn inherited_fields_and_names_have_a_budget() {
    let json = r#"{"hieratic": 1, "content": [[{"type": "cite", "to": "k1"}],
        {"type": "bibliography", "sources": "x.bib"}]}"#;
    let mut bib = String::from("@xdata{x");
    for field in ["title", "publisher", "note", "series", "abstract"] {
        let _ = write!(bib, ", {field}={{{}}}", "word ".repeat(12_000));
    }
    bib.push_str("}\n");
    for i in 0..2_000 {
        let _ = writeln!(bib, "@book{{k{i}, xdata={{x}}}}");
    }
    let found = quick(|| rendered(json, &[("x.bib", &bib)])).err().unwrap();
    assert!(found.contains("more text or names"), "{found}");

    let names = format!(
        "@book{{k1, title={{T}}, author={{a{}}}}}",
        " and a".repeat(6_000)
    );
    let many = (0..120).fold(String::new(), |all, i| {
        all + &names.replace("k1", &format!("k{i}"))
    });
    let found = quick(|| rendered(json, &[("x.bib", &many)])).err().unwrap();
    assert!(found.contains("more text or names"), "{found}");
}

#[test]
fn many_wrong_citations_are_told_quickly() {
    let cites = (0..2_000).fold(String::new(), |all, i| {
        all + &format!(r#"[{{"type": "cite", "to": "missing{i}"}}], "#)
    });
    let works = (0..2_000).fold(String::from(WORKS), |all, i| {
        all + &format!(r#", {{"key": "work-number-{i}", "type": "book", "title": "T"}}"#)
    });
    let json = format!(
        r#"{{"hieratic": 1, "content": [{cites}{{"type": "bibliography", "sources": [{works}]}}]}}"#
    );
    let found = quick(|| problems(&json));
    assert!(found[0].contains("missing0"), "{}", found[0]);
}

#[test]
fn a_date_has_at_most_one_of_each_part() {
    let days = r#"<date-part name="day"/>"#.repeat(20_000);
    let years = r#"<date-part name="year"/>"#.repeat(20_000);
    let style = format!(
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0"><info><title>t</title></info><locale><date form="text">{days}<date-part name="year"/></date></locale><citation><layout><date variable="issued" form="text">{years}</date></layout></citation><bibliography><layout><text variable="title"/></layout></bibliography></style>"#
    );
    let cites = r#"[{"type": "cite", "to": "a"}], "#.repeat(300);
    let json = format!(
        r#"{{"hieratic": 1, "content": [{cites}
            {{"type": "bibliography", "citation_style": "d.csl", "sources": [{WORKS}]}}]}}"#
    );
    let p = quick(|| rendered(&json, &[("d.csl", &style)])).unwrap();
    assert_eq!(p.paragraphs()[0], "2000");
}

#[test]
fn citations_count_in_the_order_they_are_read() {
    let a = r#"{"type": "cite", "to": "a"}"#;
    let b = r#"{"type": "cite", "to": "b"}"#;
    for (content, first, second) in [
        (
            format!(
                r#"{{"type": "figure", "caption": ["cap ", {b}], "content": [["body ", {a}]]}}"#
            ),
            "body [1]",
            "cap [2]",
        ),
        (
            format!(
                r#"{{"type": "figure", "caption_position": "above", "caption": ["cap ", {b}], "content": [["body ", {a}]]}}"#
            ),
            "cap [1]",
            "body [2]",
        ),
        (
            format!(
                r#"{{"type": "quote", "attribution": ["by ", {b}], "content": [["said ", {a}]]}}"#
            ),
            "said [1]",
            "by [2]",
        ),
    ] {
        let lines = document(&content, "numeric", "").paragraphs();
        let at = |text: &str| {
            lines
                .iter()
                .position(|l| l.ends_with(text))
                .unwrap_or_else(|| panic!("no {text} in {lines:?}"))
        };
        assert!(at(first) < at(second), "{lines:?}");
    }
    // In notes the first one has the whole work.
    let p = document(
        &format!(r#"{{"type": "figure", "caption": ["cap ", {a}], "content": [["body ", {a}]]}}"#),
        "notes",
        "",
    );
    let notes = footnotes(&p);
    assert!(
        notes[0].contains("Title A") && notes[1].contains("Ibid"),
        "{notes:?}"
    );
}

#[test]
fn numbers_of_notes_are_those_of_the_document() {
    let content = r#"["x", {"type": "endnote", "text": ["end"]}],
        ["y ", {"type": "cite", "to": "a"}], ["y ", {"type": "cite", "to": "b"}],
        ["y ", {"type": "cite", "to": "a"}]"#;
    let notes = footnotes(&document(content, "fn.csl", ""));
    assert_eq!(notes, ["Title A.", "Title B.", "Title A see n. 1."]);
    let notes = footnotes(&document(
        content,
        "fn.csl",
        r#""footnotes": {"start": 5},"#,
    ));
    assert_eq!(notes, ["Title A.", "Title B.", "Title A see n. 5."]);
    // An endnote has numbers of its own, and is not the note before.
    let p = document(
        r#"["x", {"type": "endnote", "text": ["end ", {"type": "cite", "to": "a"}]}],
           ["y ", {"type": "cite", "to": "a"}]"#,
        "fn.csl",
        "",
    );
    assert_eq!(footnotes(&p), ["Title A."]);
}

#[test]
fn prose_in_notes_has_its_words_once_and_no_stray_full_stop() {
    let p = document(
        r#"["In ", {"type": "cite", "to": "a", "show": "prose", "prefix": "see ", "suffix": ", emphasis mine"}, " it stands."],
           ["s", {"type": "footnote", "text": ["As ", {"type": "cite", "to": "b", "locator": "3"}, " says."]}]"#,
        "notes",
        "",
    );
    let lines = p.paragraphs();
    assert!(
        lines[0].starts_with("In AAA") && !lines[0].contains("see "),
        "{lines:?}"
    );
    let notes = footnotes(&p);
    assert!(
        notes[0].starts_with("see ") && notes[0].contains("emphasis mine"),
        "{notes:?}"
    );
    assert!(
        notes[1].contains("p. 3 says.") || notes[1].contains("p.\u{a0}3 says."),
        "{notes:?}"
    );
}

#[test]
fn the_table_of_contents_shows_citations() {
    let lines = document(
        r#"{"type": "toc"}, {"type": "heading", "text": ["See ", {"type": "cite", "to": "a"}, " now"]}"#,
        "numeric",
        "",
    )
    .paragraphs();
    let found = lines.iter().filter(|l| l.contains("See [1] now")).count();
    assert_eq!(found, 2, "{lines:?}");
}

#[test]
fn sources_are_named_as_they_were_written() {
    let one = |sources: &str, files: &[(&str, &str)]| {
        rendered(
            &format!(
                r#"{{"hieratic": 1, "content": [[{{"type": "cite", "to": "a"}}],
                    {{"type": "bibliography", "sources": {sources}}}]}}"#
            ),
            files,
        )
    };
    let found = one(r#""none.bib""#, &[]).err().unwrap();
    assert!(
        found.contains("/content/1/sources:") || found.contains("/content/1/sources "),
        "{found}"
    );
    assert!(!found.contains("sources/0"), "{found}");
    let book = "@book{a, title={T}, year=2000}";
    for name in ["@x.bib", "%x.bib"] {
        one(&format!("\"{name}\""), &[(name, book)]).unwrap();
    }
    let found = one(r#""@nothing here""#, &[]).err().unwrap();
    assert!(found.contains("no entry of BibTeX"), "{found}");
    // Spaces around a key do not count, in a work as in a citation.
    one(r#"[{"key": " a ", "type": "book", "title": "T"}]"#, &[]).unwrap();
}

#[test]
fn a_place_that_would_be_lost_is_an_error() {
    for show in ["year", "author", "full", "none"] {
        let found = problems(&format!(
            r#"{{"hieratic": 1, "content": [[{{"type": "cite", "to": "a", "locator": "7", "show": "{show}"}}],
                {{"type": "bibliography", "sources": [{WORKS}]}}]}}"#
        ));
        assert!(
            found.len() == 1 && found[0].contains("/show"),
            "{show}: {found:?}"
        );
    }
}

#[test]
fn the_sources_of_word_hold_only_what_it_knows() {
    let p = rendered(
        r#"{"hieratic": 1, "content": [[{"type": "cite", "to": "a"}],
            {"type": "bibliography", "sources": [
              {"key": "a", "type": "webpage", "title": "T", "issued": "-44", "URL": "javascript:alert(1)"}]}]}"#,
        &[],
    )
    .unwrap();
    for (name, data) in &p.parts {
        let text = String::from_utf8_lossy(data);
        assert!(
            !text.contains("javascript:alert") || name == "word/document.xml",
            "{name}"
        );
        assert!(!text.contains("<b:Year>-"), "{name}");
    }
}
