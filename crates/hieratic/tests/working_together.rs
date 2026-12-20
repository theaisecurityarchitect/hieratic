//! Comments, tracked changes and the places a reader fills in.

mod common;

use common::{Package, problems, render, text_of};

fn doc(text: &str) -> String {
    format!(
        r#"{{"hieratic": 1, "info": {{"author": ["Amelia Reed", "B"]}}, "content": [{{"type": "paragraph", "text": {text}}}]}}"#
    )
}

fn refused(text: &str, piece: &str) {
    let found = problems(&doc(text));
    assert!(
        found.iter().any(|p| p.contains(piece)),
        "expected \"{piece}\" in {found:?}"
    );
}

fn names(p: &Package) -> Vec<String> {
    let doc = p.document();
    let par = &doc.descendants("w:p")[0];
    par.elements().map(|e| e.name.clone()).collect()
}

#[test]
fn a_comment_with_answers() {
    let p = render(&doc(
        r#"["One ", {"type": "comment", "text": ["two ", {"type": "strong", "text": "three"}],
            "comment": ["Why ", {"type": "emph", "text": "three"}, "?"],
            "author": "Eleanor Whitcombe", "initials": "EW", "date": "2026-12-01",
            "replies": [{"comment": "Because.", "date": "2026-12-02T09:30:00Z"}, {"comment": "Fine.", "author": "Eleanor Whitcombe"}]},
            " four"]"#,
    ));
    // The marks stand around the text, and a reference follows for each.
    assert_eq!(
        names(&p),
        [
            "w:r",
            "w:commentRangeStart",
            "w:commentRangeStart",
            "w:commentRangeStart",
            "w:r",
            "w:r",
            "w:commentRangeEnd",
            "w:commentRangeEnd",
            "w:commentRangeEnd",
            "w:r",
            "w:r",
            "w:r",
            "w:r"
        ]
    );
    assert_eq!(text_of(&p.document()), "One two three four");
    let comments = p.xml("word/comments.xml");
    let found: Vec<(String, String, String, Option<String>, String)> = comments
        .elements()
        .map(|c| {
            (
                c.attr("w:id").unwrap().to_owned(),
                c.attr("w:author").unwrap().to_owned(),
                c.attr("w:initials").unwrap().to_owned(),
                c.attr("w:date").map(str::to_owned),
                text_of(c),
            )
        })
        .collect();
    let s = String::from;
    assert_eq!(
        found,
        [
            (
                s("0"),
                s("Eleanor Whitcombe"),
                s("EW"),
                Some(s("2026-12-01T00:00:00Z")),
                s("Why three?")
            ),
            // Without a name, the first author of the document signs.
            (
                s("1"),
                s("Amelia Reed"),
                s("AR"),
                Some(s("2026-12-02T09:30:00Z")),
                s("Because.")
            ),
            (s("2"), s("Eleanor Whitcombe"), s("EW"), None, s("Fine.")),
        ]
    );
    for c in comments.elements() {
        assert_eq!(c.descendants("w:annotationRef").len(), 1);
    }
    // The answers hang on the first comment.
    let threads = p.xml("word/commentsExtended.xml");
    let found: Vec<(Option<&str>, Option<&str>, Option<&str>)> = threads
        .elements()
        .map(|e| {
            (
                e.attr("w15:paraId"),
                e.attr("w15:paraIdParent"),
                e.attr("w15:done"),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            (Some("00000001"), None, Some("0")),
            (Some("00000002"), Some("00000001"), Some("0")),
            (Some("00000003"), Some("00000001"), Some("0")),
        ]
    );
    let ids: Vec<String> = comments
        .descendants("w:p")
        .iter()
        .map(|p| p.attr("w14:paraId").unwrap().to_owned())
        .collect();
    assert_eq!(ids, ["00000001", "00000002", "00000003"]);
    let types = String::from_utf8_lossy(&p.parts["[Content_Types].xml"]).into_owned();
    assert!(types.contains("/word/comments.xml") && types.contains("commentsExtended+xml"));
    let rels = String::from_utf8_lossy(&p.parts["word/_rels/document.xml.rels"]).into_owned();
    assert!(rels.contains("relationships/comments\"") && rels.contains("commentsExtended.xml"));
}

#[test]
fn plain_comments_need_no_thread_part() {
    let p = render(&doc(
        r#"[{"type": "comment", "comment": "At a point."}, {"type": "comment", "text": "x", "comment": "Settled.", "resolved": true}]"#,
    ));
    // One of them is settled, so the part is there.
    let threads = p.xml("word/commentsExtended.xml");
    let done: Vec<Option<&str>> = threads.elements().map(|e| e.attr("w15:done")).collect();
    assert_eq!(done, [Some("0"), Some("1")]);
    let p = render(&doc(r#"[{"type": "comment", "comment": "At a point."}]"#));
    assert!(!p.parts.contains_key("word/commentsExtended.xml"));
    assert_eq!(
        names(&p),
        ["w:commentRangeStart", "w:commentRangeEnd", "w:r"]
    );
    // No author anywhere: Word still gets a name.
    let p = render(
        r#"{"hieratic": 1, "content": [{"type": "paragraph", "text": [{"type": "comment", "comment": "x"}]}]}"#,
    );
    let comments = p.xml("word/comments.xml");
    assert_eq!(
        comments.elements().next().unwrap().attr("w:author"),
        Some("Author")
    );
    let plain = render(r#"{"hieratic": 1, "content": []}"#);
    assert!(!plain.parts.contains_key("word/comments.xml"));
}

#[test]
fn comments_in_headings_notes_and_references() {
    // The text of a heading with a comment still reaches the contents.
    let p = render(
        r#"{"hieratic": 1, "content": [
            {"type": "toc"},
            {"type": "heading", "label": "h", "text": ["About ", {"type": "comment", "text": "fees", "comment": "Check."}]},
            {"type": "paragraph", "text": ["See ", {"type": "ref", "to": "h", "form": "text"}, ".",
                {"type": "comment", "text": ["noted", {"type": "footnote", "text": "A note in a comment's text."}], "comment": "x"}]}
        ]}"#,
    );
    let text = text_of(&p.document());
    assert!(text.matches("About fees").count() >= 3, "{text}");
    assert_eq!(p.xml("word/comments.xml").elements().count(), 2);
    assert!(p.parts.contains_key("word/footnotes.xml"));
}

#[test]
fn what_is_wrong_with_a_comment_is_said() {
    refused(r#"[{"type": "comment", "text": "x"}]"#, "comment");
    refused(r#"[{"type": "comment", "comment": " "}]"#, "needs text");
    refused(
        r#"[{"type": "comment", "comment": ["x", {"type": "link", "to": "https://example.org"}]}]"#,
        "holds text only",
    );
    refused(
        r#"[{"type": "comment", "text": [{"type": "comment", "comment": "inner"}], "comment": "outer"}]"#,
        "inside the text of another comment",
    );
    refused(
        r#"[{"type": "comment", "comment": "x", "date": "tomorrow"}]"#,
        "not a date",
    );
    refused(
        r#"[{"type": "comment", "comment": "x", "author": ""}]"#,
        "1 to 255",
    );
    refused(
        r#"[{"type": "comment", "comment": "x", "initials": "ABCDEFGHIJ"}]"#,
        "1 to 9",
    );
    refused(
        r#"[{"type": "comment", "comment": "x", "replies": [{"comment": ""}]}]"#,
        "needs text",
    );
    refused(
        r#"[{"type": "footnote", "text": [{"type": "comment", "comment": "x"}]}]"#,
        "not in a note",
    );
    let found = problems(
        r#"{"hieratic": 1, "page": {"header": [{"type": "paragraph", "text": [{"type": "comment", "comment": "x"}]}]}, "content": []}"#,
    );
    assert!(
        found.iter().any(|p| p.contains("a header or a footer")),
        "{found:?}"
    );
}

#[test]
fn tracked_changes() {
    let p = render(&doc(r#"["The fee is ",
            {"type": "deleted", "text": "400\tpounds", "author": "E. W.", "date": "2026-12-03"},
            {"type": "inserted", "text": ["4", {"type": "strong", "text": "20"}]},
            {"type": "link", "to": "https://example.org", "text": [{"type": "inserted", "text": "here"}]}]"#));
    assert_eq!(names(&p), ["w:r", "w:del", "w:ins", "w:hyperlink"]);
    let doc = p.document();
    let del = &doc.descendants("w:del")[0];
    assert_eq!(del.attr("w:author"), Some("E. W."));
    assert_eq!(del.attr("w:date"), Some("2026-12-03T00:00:00Z"));
    // What was taken out has an element of its own, and no other text.
    assert_eq!(del.descendants("w:t").len(), 0);
    let gone: Vec<String> = del
        .descendants("w:delText")
        .iter()
        .map(|e| e.text())
        .collect();
    assert_eq!(gone, ["400", "pounds"]);
    assert_eq!(del.descendants("w:tab").len(), 1);
    let ins = doc.descendants("w:ins");
    assert_eq!(ins.len(), 2);
    assert_eq!(ins[0].attr("w:author"), Some("Amelia Reed"));
    assert_eq!(ins[0].attr("w:date"), None);
    assert_eq!(text_of(ins[0]), "420");
    assert_eq!(ins[0].descendants("w:b").len(), 1);
    // Every change has a number of its own.
    let mut ids: Vec<&str> = doc
        .descendants("w:ins")
        .iter()
        .chain(doc.descendants("w:del").iter())
        .map(|e| e.attr("w:id").unwrap())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 3);
    // A heading that lost a word is listed without it.
    let p = render(
        r#"{"hieratic": 1, "content": [{"type": "toc"},
            {"type": "heading", "text": ["Old", {"type": "deleted", "text": " and gone"}, {"type": "inserted", "text": " and new"}]}]}"#,
    );
    let text = text_of(&p.document());
    assert!(
        text.contains("Old and new") && !text.contains("Old and gone and new1"),
        "{text}"
    );
    refused(
        r#"[{"type": "inserted", "text": [{"type": "footnote", "text": "n"}]}]"#,
        "holds text only",
    );
    refused(r#"[{"type": "deleted", "text": ""}]"#, "needs text");
    refused(r#"[{"type": "deleted"}]"#, "text");
    refused(
        r#"[{"type": "inserted", "text": "x", "date": "2026-02-30"}]"#,
        "not a date",
    );
}

/// The properties and the text of every control of the document.
fn controls(p: &Package) -> Vec<(Vec<String>, String)> {
    p.document()
        .descendants("w:sdt")
        .iter()
        .map(|sdt| {
            let pr = sdt.child("w:sdtPr").unwrap();
            (
                pr.elements().map(|e| e.name.clone()).collect(),
                text_of(sdt.child("w:sdtContent").unwrap()),
            )
        })
        .collect()
}

#[test]
fn places_to_fill_in() {
    let p = render(&doc(r#"[
        {"type": "control", "title": "Name", "tag": "name", "placeholder": "Your name"},
        {"type": "control", "value": "Acme & Co", "bold": true, "lock": "content"},
        {"type": "control", "multiline": true, "value": "a\nb", "lock": "control"},
        {"type": "control", "kind": "choice", "options": ["Basic", {"text": "Premium (24/7)", "value": "premium"}], "value": "premium", "lock": "both"},
        {"type": "control", "kind": "combo", "options": ["Phone", "E-mail"], "value": "Fax"},
        {"type": "control", "kind": "combo", "options": [1, 2]},
        {"type": "control", "kind": "date", "value": "2027-02-01", "format": "d.M.yy"},
        {"type": "control", "kind": "date"},
        {"type": "control", "kind": "checkbox", "checked": true},
        {"type": "control", "kind": "checkbox"}
        ]"#));
    let found = controls(&p);
    let s = |names: &[&str], text: &str| {
        (
            names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>(),
            text.to_owned(),
        )
    };
    assert_eq!(
        found,
        [
            s(
                &[
                    "w:alias",
                    "w:tag",
                    "w:id",
                    "w:placeholder",
                    "w:showingPlcHdr",
                    "w:text"
                ],
                "Your name"
            ),
            s(
                &["w:rPr", "w:id", "w:lock", "w:placeholder", "w:text"],
                "Acme & Co"
            ),
            // The line break is an element between the two.
            s(&["w:id", "w:lock", "w:placeholder", "w:text"], "ab"),
            s(
                &["w:id", "w:lock", "w:placeholder", "w:dropDownList"],
                "Premium (24/7)"
            ),
            s(&["w:id", "w:placeholder", "w:comboBox"], "Fax"),
            s(
                &["w:id", "w:placeholder", "w:showingPlcHdr", "w:comboBox"],
                "Choose an item."
            ),
            s(&["w:id", "w:placeholder", "w:date"], "1.2.27"),
            s(
                &["w:id", "w:placeholder", "w:showingPlcHdr", "w:date"],
                "Click or tap to enter a date."
            ),
            s(&["w:rPr", "w:id", "w14:checkbox"], "\u{2612}"),
            s(&["w:rPr", "w:id", "w14:checkbox"], "\u{2610}"),
        ]
    );
    let doc = p.document();
    let locks: Vec<&str> = doc
        .descendants("w:lock")
        .iter()
        .map(|l| l.attr("w:val").unwrap())
        .collect();
    assert_eq!(locks, ["contentLocked", "sdtLocked", "sdtContentLocked"]);
    assert_eq!(doc.descendants("w:text")[2].attr("w:multiLine"), Some("1"));
    assert_eq!(doc.descendants("w:sdt")[2].descendants("w:br").len(), 1);
    let items: Vec<(&str, &str)> = doc.descendants("w:dropDownList")[0]
        .elements()
        .map(|i| (i.attr("w:displayText").unwrap(), i.attr("w:value").unwrap()))
        .collect();
    assert_eq!(items, [("Basic", "Basic"), ("Premium (24/7)", "premium")]);
    let date = &doc.descendants("w:date")[0];
    assert_eq!(date.attr("w:fullDate"), Some("2027-02-01T00:00:00Z"));
    assert_eq!(
        date.child("w:dateFormat").unwrap().attr("w:val"),
        Some("d.M.yy")
    );
    let ticks: Vec<&str> = doc
        .descendants("w14:checked")
        .iter()
        .map(|c| c.attr("w14:val").unwrap())
        .collect();
    assert_eq!(ticks, ["1", "0"]);
    // The numbers of the controls differ.
    let mut ids: Vec<String> = doc
        .descendants("w:sdtPr")
        .iter()
        .map(|pr| pr.child("w:id").unwrap().attr("w:val").unwrap().to_owned())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 10);
    // A control in a header, and in a German document.
    let p = render(
        r#"{"hieratic": 1, "lang": "de-DE", "page": {"header": [{"type": "paragraph", "text": [{"type": "control", "kind": "date"}]}]}, "content": []}"#,
    );
    let header = p.xml("word/header1.xml");
    assert_eq!(header.descendants("w:lid")[0].attr("w:val"), Some("de-DE"));
}

#[test]
fn what_is_wrong_with_a_control_is_said() {
    refused(
        r#"[{"type": "control", "kind": "choice"}]"#,
        "something to choose from",
    );
    refused(
        r#"[{"type": "control", "options": ["a"]}]"#,
        "only \"choice\" and \"combo\"",
    );
    refused(
        r#"[{"type": "control", "kind": "choice", "options": ["a", "b"], "value": "c"}]"#,
        "none of the choices",
    );
    refused(
        r#"[{"type": "control", "kind": "choice", "options": ["a", "a"]}]"#,
        "there twice",
    );
    refused(
        r#"[{"type": "control", "kind": "choice", "options": [{"value": "a"}]}]"#,
        "needs a \"text\"",
    );
    refused(
        r#"[{"type": "control", "kind": "date", "value": "soon"}]"#,
        "is a date",
    );
    refused(
        r#"[{"type": "control", "kind": "date", "format": "d MMMMM yyyy"}]"#,
        "a date format is made of",
    );
    refused(
        r#"[{"type": "control", "format": "dd"}]"#,
        "only a date control",
    );
    refused(
        r#"[{"type": "control", "checked": true}]"#,
        "only a check box",
    );
    refused(
        r#"[{"type": "control", "kind": "checkbox", "value": "x"}]"#,
        "has no value",
    );
    refused(r#"[{"type": "control", "value": "a\nb"}]"#, "several lines");
    refused(
        r#"[{"type": "control", "kind": "date", "multiline": true}]"#,
        "only a text control",
    );
    refused(r#"[{"type": "control", "title": ""}]"#, "1 to 255");
    refused(r#"[{"type": "control", "kind": "slider"}]"#, "checkbox");
    refused(r#"[{"type": "control", "lock": "all"}]"#, "both");
}
