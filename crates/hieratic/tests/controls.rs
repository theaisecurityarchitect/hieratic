//! Controls around blocks, parts the reader can repeat, and data.

mod common;

use common::{Package, problems, render, render_content, text_of};
use hieratic::xml::Element;

#[track_caller]
fn refused(content: &str, path: &str, piece: &str) {
    let found = problems(&format!(r#"{{"hieratic": 1, "content": {content}}}"#));
    assert!(
        found.len() == 1 && found[0].contains(path) && found[0].contains(piece),
        "expected only \"{path}\" with \"{piece}\" in {found:?}"
    );
}

fn names(sdt: &Element) -> Vec<&str> {
    sdt.child("w:sdtPr")
        .unwrap()
        .elements()
        .map(|e| e.name.as_str())
        .collect()
}

fn data(p: &Package) -> String {
    let xml = String::from_utf8(p.parts["customXml/item2.xml"].clone()).unwrap();
    xml.split_once("<form xmlns=\"urn:hieratic:form\">")
        .unwrap()
        .1
        .replace("</form>", "")
}

/// Follows a path such as /ns0:form[1]/ns0:a[1]/ns0:item[2] in the data.
fn follow(root: &Element, path: &str) -> String {
    let mut at = root;
    for step in path.split('/').skip(2) {
        let (name, number) = step
            .strip_prefix("ns0:")
            .unwrap()
            .trim_end_matches(']')
            .split_once('[')
            .unwrap();
        let number: usize = number.parse().unwrap();
        at = at
            .elements()
            .filter(|e| e.name == name)
            .nth(number - 1)
            .unwrap_or_else(|| panic!("{path} leads nowhere"));
    }
    at.text()
}

#[test]
fn a_control_holds_blocks() {
    let p = render_content(
        r##"[{"type": "toc"},
        {"type": "control", "title": "Terms", "tag": "terms", "lock": "text", "frame": "tags", "frame_color": "#c00000", "content": [
            {"type": "heading", "text": "Liability", "label": "l"},
            ["It ends on ", {"type": "control", "kind": "date"}, "."],
            {"type": "table", "rows": [["a"]]}]},
        {"type": "table", "rows": [["b"]]},
        {"type": "control", "title": "Report", "lock": "both", "placeholder": "Write here", "content": []},
        ["See ", {"type": "ref", "to": "l", "form": "text"}]]"##,
    );
    let doc = p.document();
    let body = doc.child("w:body").unwrap();
    let own: Vec<&Element> = body
        .elements()
        .filter(|e| {
            e.name == "w:sdt" && e.child("w:sdtPr").unwrap().child("w:docPartObj").is_none()
        })
        .collect();
    assert_eq!(own.len(), 2);
    assert_eq!(
        names(own[0]),
        [
            "w:alias",
            "w:tag",
            "w:id",
            "w:lock",
            "w15:color",
            "w15:appearance",
            "w:group"
        ]
    );
    assert_eq!(
        names(own[1]),
        [
            "w:alias",
            "w:id",
            "w:lock",
            "w:placeholder",
            "w:showingPlcHdr"
        ]
    );
    assert_eq!(text_of(own[1]), "Write here");
    // A heading in a control is listed and can be referred to, and the
    // control does not end in a table.
    let text = p.text();
    assert_eq!(text.matches("Liability").count(), 3, "{text}");
    let content = own[0].child("w:sdtContent").unwrap();
    assert_eq!(content.elements().last().unwrap().name, "w:p");
}

#[test]
fn a_control_can_start_an_entry_of_a_list() {
    let p = render_content(
        r#"[{"type": "list", "items": [
            [{"type": "control", "content": [{"type": "control", "content": ["in it"]}, "more"]}], "plain"]}]"#,
    );
    let doc = p.document();
    let marked: Vec<String> = doc
        .descendants("w:p")
        .into_iter()
        .filter(|p| !p.descendants("w:numPr").is_empty())
        .map(text_of)
        .collect();
    assert_eq!(marked, ["in it", "plain"]);
}

#[test]
fn parts_can_be_repeated() {
    let p = render_content(
        r#"[{"type": "control", "title": "Points", "item_title": "Point", "adding": false, "items": [["a", "b"], "c", {"type": "table", "rows": [["d"]]}]},
            {"type": "table", "header": [["H"]], "repeat_rows": true, "rows": [["1"], ["2"]]},
            {"type": "table", "repeat_rows": false, "rows": [["3"]]}]"#,
    );
    let doc = p.document();
    let sections = doc.descendants("w15:repeatingSection");
    assert_eq!(sections.len(), 2);
    assert_eq!(
        sections[0]
            .elements()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        ["w15:sectionTitle", "w15:doNotAllowInsertDeleteSection"]
    );
    assert_eq!(doc.descendants("w15:repeatingSectionItem").len(), 5);
    // The header stays outside.
    let table = doc.descendants("w:tbl")[1];
    let outer: Vec<&str> = table.elements().map(|e| e.name.as_str()).collect();
    assert_eq!(outer, ["w:tblPr", "w:tblGrid", "w:tr", "w:sdt"]);
    assert_eq!(text_of(table), "H12");
    // Every control has a number of its own.
    let mut ids: Vec<&str> = doc
        .descendants("w:sdtPr")
        .iter()
        .filter_map(|pr| pr.child("w:id")?.attr("w:val"))
        .collect();
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all);
}

#[test]
fn controls_are_bound_to_data() {
    let p = render(
        r#"{"hieratic": 1, "lang": "de-DE",
        "page": {"header": [[{"type": "control", "bind": "customer.name"}]]},
        "content": [
          [{"type": "control", "bind": "customer.name", "value": "A & <B>"}, {"type": "control", "bind": "customer.city"}],
          [{"type": "control", "kind": "date", "bind": "day", "value": "2026-01-31", "format": "d.M.yy"},
           {"type": "control", "kind": "date", "bind": "day", "format": "dd.MM.yyyy"}],
          [{"type": "control", "kind": "checkbox", "bind": "ok"}, {"type": "control", "kind": "checkbox", "bind": "ok", "checked": true}],
          [{"type": "control", "kind": "choice", "bind": "plan", "options": [{"text": "Big", "value": "b"}]}, {"type": "control", "bind": "plan", "value": "b"}],
          {"type": "control", "bind": "people", "items": [
            [[{"type": "control", "bind": "name", "value": "Ada"}]],
            [[{"type": "control", "bind": "name", "value": "Bo"}],
             {"type": "table", "repeat_rows": {"bind": "jobs"}, "rows": [[[{"type": "control", "bind": "name", "value": "x"}]], [[{"type": "control", "bind": "name", "value": "y"}]]]}]]}
        ]}"#,
    );
    let lines = p.paragraphs();
    assert_eq!(
        lines[0],
        "A & <B>Klicken oder tippen Sie hier, um Text einzugeben."
    );
    assert_eq!(lines[1], "31.1.2631.01.2026");
    assert_eq!(lines[2], "\u{2612}\u{2612}");
    assert_eq!(lines[3], "Bigb");
    assert_eq!(
        data(&p),
        "<customer><city></city><name>A &amp; &lt;B&gt;</name></customer><day>2026-01-31</day><ok>true</ok>\
         <people><item><name>Ada</name></item><item><jobs><item><name>x</name></item><item><name>y</name></item></jobs><name>Bo</name></item></people>\
         <plan>b</plan>"
    );
    // Every control leads to its value.
    let store = p.xml("customXml/item2.xml");
    let props = p.xml("customXml/itemProps2.xml");
    let header = p
        .parts
        .keys()
        .find(|n| n.starts_with("word/header"))
        .unwrap();
    let mut seen = 0;
    for part in ["word/document.xml", header.as_str()] {
        for sdt in p.xml(part).descendants("w:sdt") {
            let pr = sdt.child("w:sdtPr").unwrap();
            let Some(bind) = pr.child("w:dataBinding") else {
                continue;
            };
            assert_eq!(bind.attr("w:storeItemID"), props.attr("ds:itemID"));
            assert_eq!(
                bind.attr("w:prefixMappings"),
                Some("xmlns:ns0='urn:hieratic:form' ")
            );
            let value = follow(&store, bind.attr("w:xpath").unwrap());
            if pr.child("w:text").is_some() && pr.child("w:showingPlcHdr").is_none() {
                assert_eq!(value, text_of(sdt));
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 7);
    let outer: Vec<String> = p
        .document()
        .descendants("w15:dataBinding")
        .iter()
        .map(|b| b.attr("w:xpath").unwrap().to_owned())
        // Those of boxes to tick have the same name.
        .filter(|path| !path.ends_with("ns0:ok[1]"))
        .collect();
    assert_eq!(
        outer,
        [
            "/ns0:form[1]/ns0:people[1]/ns0:item",
            "/ns0:form[1]/ns0:people[1]/ns0:item[2]/ns0:jobs[1]/ns0:item"
        ]
    );
}

#[test]
fn the_words_of_empty_controls_are_kept_once() {
    let p = render_content(
        r#"[[{"type": "control"}, {"type": "control", "value": "x"}, {"type": "control", "placeholder": "Town"}, {"type": "control", "placeholder": "Town", "lang": "de"}]]"#,
    );
    let glossary = p.xml("word/glossary/document.xml");
    let words: Vec<(String, String)> = glossary
        .descendants("w:docPart")
        .iter()
        .map(|part| {
            let name = part.child("w:docPartPr").unwrap().child("w:name").unwrap();
            (name.attr("w:val").unwrap().to_owned(), text_of(part))
        })
        .collect();
    assert_eq!(
        words.iter().map(|w| w.1.as_str()).collect::<Vec<_>>(),
        ["Click or tap here to enter text.", "Town"]
    );
    let used: Vec<String> = p
        .document()
        .descendants("w:docPart")
        .iter()
        .map(|d| d.attr("w:val").unwrap().to_owned())
        .collect();
    assert_eq!(
        used,
        [&*words[0].0, &*words[0].0, &*words[1].0, &*words[1].0]
    );
}

#[test]
fn mistakes_are_told() {
    refused(
        r#"[{"type": "control", "kind": "text", "content": ["a"]}]"#,
        "/content/0/kind",
        "holds blocks",
    );
    refused(
        r#"[{"type": "control", "content": ["a"], "items": ["b"]}]"#,
        "/content/0/content",
        "either",
    );
    refused(
        r#"[["a ", {"type": "control", "content": ["a"]}]]"#,
        "/content/0/1",
        "in a line of text",
    );
    refused(
        r#"[{"type": "control", "items": []}]"#,
        "/content/0/items",
        "at least one",
    );
    refused(
        r#"[{"type": "control", "content": ["a"], "bind": "x"}]"#,
        "/content/0/bind",
        "cannot be bound",
    );
    refused(
        r#"[{"type": "control", "content": ["a"], "adding": false}]"#,
        "/content/0/adding",
        "only a control with \"items\"",
    );
    refused(
        r#"[{"type": "control", "items": ["a"], "lock": "text"}]"#,
        "/content/0/lock",
        "goes with \"content\"",
    );
    refused(
        r#"[{"type": "control", "content": ["a"], "placeholder": "x"}]"#,
        "/content/0/placeholder",
        "there is some",
    );
    refused(
        r#"[{"type": "control", "content": [{"type": "quote", "content": [{"type": "section", "content": ["a"]}]}]}]"#,
        "/content/0/content/0/content/0",
        "top level",
    );
    refused(
        r#"[{"type": "control", "items": [[{"type": "section", "content": ["a"]}]]}]"#,
        "/content/0/items/0/0",
        "top level",
    );
    refused(
        r#"[{"type": "control", "content": [{"type": "section", "cover": true, "content": ["a"]}]}]"#,
        "/content/0/content/0/cover",
        "first entry",
    );
    refused(
        r#"[{"type": "quote", "content": [{"type": "bibliography", "sources": ["@misc{a, title={T}}"]}]}]"#,
        "/content/0/content/0",
        "a bibliography stands",
    );
    refused(
        r#"[{"type": "table", "repeat_rows": true, "header": [["a"]], "rows": []}]"#,
        "/content/0/repeat_rows",
        "no row",
    );
    for name in ["", "a b", "1a", "a..b", "ä", "xmlish", "a.b.c.d.e.f.g.h.i"] {
        refused(
            &format!(r#"[[{{"type": "control", "bind": "{name}"}}]]"#),
            "/content/0/0/bind",
            "cannot name a value",
        );
    }
    // One name is one thing, with one value.
    let two =
        |a: &str, b: &str| format!(r#"[[{{"type": "control", {a}}}, {{"type": "control", {b}}}]]"#);
    refused(
        &two(
            r#""bind": "a", "value": "1""#,
            r#""bind": "a", "value": "2""#,
        ),
        "/content/0/1/bind",
        "at another place",
    );
    refused(
        &two(r#""bind": "a""#, r#""bind": "a.b""#),
        "/content/0/1/bind",
        "something else",
    );
    refused(
        &two(r#""bind": "a""#, r#""bind": "a", "kind": "date""#),
        "/content/0/1/bind",
        "something else",
    );
    refused(
        &two(
            r#""bind": "a", "value": "z""#,
            r#""bind": "a", "kind": "choice", "options": ["x"]"#,
        ),
        "/content/0/1/bind",
        "none of the choices",
    );
    refused(
        &two(
            r#""bind": "a", "value": "1\n2", "multiline": true"#,
            r#""bind": "a""#,
        ),
        "/content/0/1/bind",
        "several lines",
    );
    refused(
        r#"[{"type": "control", "bind": "a", "items": ["x"]}, {"type": "control", "bind": "a", "items": ["x", "y"]}]"#,
        "/content/1/bind",
        "2 parts here and 1",
    );
}

#[test]
fn many_bound_controls_are_quick() {
    let rows = (0..2_000).fold(String::new(), |all, i| {
        let comma = if i > 0 { "," } else { "" };
        all + &format!(
            r#"{comma}[[{{"type": "control", "bind": "a", "value": "v{i}"}}], [{{"type": "control", "bind": "b.c"}}]]"#
        )
    });
    let start = std::time::Instant::now();
    let p = render_content(&format!(
        r#"[{{"type": "table", "repeat_rows": {{"bind": "t"}}, "rows": [{rows}]}}]"#
    ));
    assert!(data(&p).contains("<a>v1999</a>"));
    let took = start.elapsed();
    assert!(took.as_secs() < 20, "took {took:?}");
}

#[test]
fn sections_stand_in_controls() {
    let p = render_content(
        r#"["A", {"type": "control", "title": "Outer", "content": [
              "B",
              {"type": "section", "page": {"landscape": true}, "content": ["C", {"type": "table", "rows": [["D"]]}]},
              {"type": "control", "title": "Inner", "content": [
                {"type": "section", "page": {"columns": 2}, "content": ["E"]}]}]},
            "F",
            {"type": "control", "content": [{"type": "bibliography", "all": true, "sources": ["@misc{a, title={T}}"]}]}]"#,
    );
    let doc = p.document();
    let body = doc.child("w:body").unwrap();
    let outer: Vec<&str> = body.elements().map(|e| e.name.as_str()).collect();
    assert_eq!(outer, ["w:p", "w:sdt", "w:p", "w:sdt", "w:sectPr"]);
    // What each section ends with, and what it looks like.
    let marks = doc.descendants("w:sectPr");
    assert_eq!(marks.len(), 4);
    let wide = |i: usize| marks[i].child("w:pgSz").unwrap().attr("w:orient");
    assert_eq!(wide(1), Some("landscape"));
    assert!(wide(0).is_none() && wide(2).is_none() && wide(3).is_none());
    let columns = marks[2].child("w:cols").unwrap().attr("w:num");
    assert_eq!(columns, Some("2"));
    let ends: Vec<String> = doc
        .descendants("w:p")
        .iter()
        .filter(|p| !p.descendants("w:sectPr").is_empty())
        .map(|p| text_of(p))
        .collect();
    assert_eq!(ends, ["B", "", "E"]);
    let first = body.child("w:sdt").unwrap();
    assert_eq!(first.descendants("w:sectPr").len(), 3);
    // Nothing but a control with one section.
    let p = render_content(
        r#"[{"type": "control", "content": {"type": "section", "content": {"type": "table", "rows": [["a"]]}}}]"#,
    );
    assert_eq!(p.document().descendants("w:sectPr").len(), 1);
}

#[test]
fn rows_a_cell_spans_repeat_together() {
    let p = render_content(
        r#"[{"type": "table", "header": [["R", "N"]], "repeat_rows": {"bind": "rooms"}, "rows": [
            [{"content": [[{"type": "control", "bind": "name", "value": "Hall"}]], "rowspan": 2}, "1"],
            [[{"type": "control", "bind": "lamp", "value": "L1"}]],
            ["Cellar", [{"type": "control", "bind": "lamp", "value": "L2"}]]]}]"#,
    );
    let doc = p.document();
    let parts: Vec<usize> = doc
        .descendants("w:sdt")
        .iter()
        .filter(|s| {
            s.child("w:sdtPr")
                .is_some_and(|p| p.child("w15:repeatingSectionItem").is_some())
        })
        .map(|s| {
            s.child("w:sdtContent")
                .unwrap()
                .elements()
                .filter(|e| e.name == "w:tr")
                .count()
        })
        .collect();
    assert_eq!(parts, [2, 1]);
    assert!(
        data(&p)
            .contains("<item><lamp>L1</lamp><name>Hall</name></item><item><lamp>L2</lamp></item>"),
        "{}",
        data(&p)
    );
}

#[test]
fn dates_have_names() {
    let shown = |lang: &str, format: &str| {
        render_content(&format!(
            r#"[[{{"type": "control", "kind": "date", "lang": "{lang}", "value": "2026-03-05", "format": "{format}"}}]]"#
        ))
        .text()
    };
    assert_eq!(
        shown("en-US", "dddd, MMMM d, yyyy"),
        "Thursday, March 5, 2026"
    );
    assert_eq!(shown("de-DE", "ddd d. MMM yy"), "Do. 5. März 26");
    assert_eq!(shown("es-ES", "d 'de' MMMM"), "5 de marzo");
    assert_eq!(shown("pl-PL", "d MMMM yyyy"), "5 marca 2026");
    assert_eq!(shown("pl-PL", "MMMM yyyy"), "marzec 2026");
    for wrong in ["d 'de MMMM", "''", "dddddd", "-"] {
        refused(
            &format!(r#"[[{{"type": "control", "kind": "date", "format": "{wrong}"}}]]"#),
            "/content/0/0/format",
            "a date format",
        );
    }
}
