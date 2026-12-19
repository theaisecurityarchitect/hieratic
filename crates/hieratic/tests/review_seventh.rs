//! What the seventh review found in changing places and in the checks on
//! files: each finding, and that it is fixed.

mod common;

use common::raw::{Raw, p, table};
use common::{Package, text_of};
use hieratic::{Files, Options};

const FOOTER_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml";

fn change(file: Vec<u8>, changes: &str) -> Result<Package, Vec<String>> {
    let json = format!(
        r#"{{"hieratic": 1, "edit": "f.docx", "data": {{"n": 12.5, "none": []}}, "changes": [{changes}]}}"#
    );
    let mut files = Files::new();
    files.insert("f.docx", file);
    let options = Options {
        files,
        ..Options::default()
    };
    hieratic::render(json.as_bytes(), &options)
        .map(|bytes| Package::open(&bytes))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn changed(body: &str, changes: &str) -> Package {
    change(Raw::new(body).file(), changes).unwrap_or_else(|e| panic!("{e:?}"))
}

#[track_caller]
fn refused(body: &str, changes: &str, piece: &str) {
    problem(Raw::new(body).file(), changes, piece);
}

#[track_caller]
fn problem(file: Vec<u8>, changes: &str, piece: &str) {
    let found = change(file, changes).err().unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

/// The names of the elements of the first paragraph in order, with the
/// texts.
fn pieces(p: &Package) -> Vec<String> {
    p.document().descendants("w:p")[0]
        .elements()
        .map(|e| match e.name.as_str() {
            "w:r" => text_of(e),
            name => format!(
                "{}{}",
                name.trim_start_matches("w:"),
                e.attr("w:id").unwrap_or_default()
            ),
        })
        .collect()
}

fn run(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn start(id: u8, name: &str) -> String {
    format!(r#"<w:bookmarkStart w:id="{id}" w:name="{name}"/>"#)
}

fn end(id: u8) -> String {
    format!(r#"<w:bookmarkEnd w:id="{id}"/>"#)
}

const BOOKMARK: &str = r#"{"bookmark": "b", "text": "new"}"#;

// -- what a new text may not touch ------------------------------------------

#[test]
fn a_new_text_wipes_out_nothing_but_text() {
    for (inner, what) in [
        ("<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath>", "a formula"),
        (
            r#"<w:r><w:sym w:font="Wingdings" w:char="F0E0"/></w:r>"#,
            "a symbol",
        ),
        (
            r#"<w:r><w:ruby><w:rt/><w:rubyBase/></w:ruby></w:r>"#,
            "a reading aid",
        ),
        (
            r#"<w:r><w:ptab w:relativeTo="margin" w:alignment="right" w:leader="none"/></w:r>"#,
            "more than plain text",
        ),
        (
            r#"<w:moveFromRangeStart w:id="3" w:name="m"/>"#,
            "a marked range",
        ),
        (r#"<w:customXmlDelRangeStart w:id="3"/>"#, "a marked range"),
    ] {
        let body = format!("<w:p>{}{inner}</w:p>{}", run("a"), p("b"));
        refused(&body, r#"{"block": 1, "text": "new"}"#, what);
    }
}

#[test]
fn marks_stay_on_their_side_of_a_new_text() {
    // A range others may edit stays around the text.
    let body = format!(
        r#"<w:p><w:permStart w:id="7" w:edGrp="everyone"/>{}<w:permEnd w:id="7"/></w:p>"#,
        run("old")
    );
    let out = changed(&body, r#"{"block": 1, "text": "new"}"#);
    assert_eq!(pieces(&out), ["permStart7", "new", "permEnd7"]);
    // A bookmark that ends in the middle of another does not grow.
    let body = format!(
        "<w:p>{}{}{}{}{}{}{}</w:p>",
        start(1, "a"),
        run("one"),
        start(2, "b"),
        run("two"),
        end(1),
        run("three"),
        end(2),
    );
    let out = changed(&body, BOOKMARK);
    assert_eq!(
        pieces(&out),
        [
            "bookmarkStart1",
            "one",
            "bookmarkStart2",
            "bookmarkEnd1",
            "new",
            "bookmarkEnd2"
        ]
    );
    // An empty bookmark takes the text in.
    let body = format!("<w:p>{}{}</w:p>", start(1, "b"), end(1));
    let out = changed(&body, r#"{"block": 1, "text": "new"}"#);
    assert_eq!(pieces(&out), ["bookmarkStart1", "new", "bookmarkEnd1"]);
}

#[test]
fn a_bookmark_is_set_only_among_text() {
    // Between paragraphs inside a content control.
    let body = format!(
        "<w:sdt><w:sdtPr/><w:sdtContent>{}{}{}</w:sdtContent></w:sdt>",
        start(1, "b"),
        end(1),
        "<w:customXml/>"
    );
    refused(
        &format!("{body}{}", p("x")),
        BOOKMARK,
        "does not lie within one paragraph",
    );
    for (open, close, what) in [
        (
            r#"<w:del w:id="9" w:author="A">"#,
            "</w:del>",
            "deleted or moved away",
        ),
        ("<m:oMath>", "</m:oMath>", "a formula"),
    ] {
        let body = format!("<w:p>{open}{}{}{close}</w:p>", start(1, "b"), end(1));
        refused(&body, BOOKMARK, what);
    }
}

// -- content controls ---------------------------------------------------------

fn control(pr: &str, content: &str) -> String {
    format!(
        r#"<w:sdt><w:sdtPr><w:tag w:val="c"/>{pr}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>"#
    )
}

const CONTROL: &str = r#"{"control": "c", "text": "new"}"#;

#[test]
fn a_control_keeps_the_marks_inside_it() {
    let inner = control("", &format!("{}{}{}", start(1, "x"), run("old"), end(2)));
    let body = format!("<w:p>{}{inner}{}</w:p>", start(2, "y"), end(1));
    let out = changed(&body, CONTROL);
    let doc = out.document();
    assert_eq!(doc.descendants("w:bookmarkStart").len(), 2);
    assert_eq!(doc.descendants("w:bookmarkEnd").len(), 2);
    // Also those of paragraphs that go.
    let content = format!(
        "{}<w:p>{}{}</w:p>{}",
        p("one"),
        start(1, "x"),
        run("two"),
        end(1)
    );
    let out = changed(&format!("{}{}", control("", &content), p("z")), CONTROL);
    let doc = out.document();
    assert_eq!(doc.descendants("w:bookmarkStart").len(), 1);
    assert_eq!(doc.descendants("w:bookmarkEnd").len(), 1);
    assert_eq!(text_of(doc.descendants("w:sdtContent")[0]), "new");
}

#[test]
fn a_control_with_a_section_break_is_left_alone() {
    let content = format!(
        "{}<w:p><w:pPr><w:sectPr/></w:pPr>{}</w:p>",
        p("one"),
        run("two")
    );
    refused(
        &format!("{}{}", control("", &content), p("z")),
        CONTROL,
        "a section break",
    );
}

#[test]
fn a_control_is_changed_only_where_text_can_stand() {
    let body = format!(
        r#"<w:p><w:del w:id="5" w:author="A">{}</w:del></w:p>"#,
        control("", "<w:r><w:delText>x</w:delText></w:r>")
    );
    refused(&body, CONTROL, "deleted or moved away");
    let twice = control("", &run("x")).replace(
        "<w:sdtContent>",
        r#"<w:sdtPr><w:lock w:val="contentLocked"/></w:sdtPr><w:sdtContent>"#,
    );
    refused(
        &format!("<w:p>{twice}</w:p>"),
        CONTROL,
        "says twice what it is",
    );
}

#[test]
fn a_choice_is_found_by_what_is_shown_first() {
    let list = r#"<w:dropDownList><w:listItem w:displayText="2" w:value="1"/><w:listItem w:displayText="1" w:value="9"/></w:dropDownList>"#;
    let body = format!("<w:p>{}</w:p>", control(list, &run("x")));
    let out = changed(&body, r#"{"control": "c", "text": "1"}"#);
    assert_eq!(text_of(out.document().descendants("w:p")[0]), "1");
    let list = out.document();
    assert_eq!(
        list.descendants("w:dropDownList")[0].attr("w:lastValue"),
        Some("9")
    );
}

#[test]
fn a_control_that_lost_all_it_held_goes_too() {
    let body = format!("{}{}", control("", &p("x")), p("y"));
    let out = changed(&body, r#"{"block": 1, "remove": true}"#);
    assert!(out.document().descendants("w:sdt").is_empty());
}

// -- joined cells --------------------------------------------------------------

fn joined(merge: &str, text: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/>{merge}</w:tcPr>{}</w:tc>"#,
        p(text)
    )
}

fn joined_table() -> String {
    let restart = r#"<w:vMerge w:val="restart"/>"#;
    format!(
        "{}{}",
        table(&format!(
            "<w:tr>{}{}</w:tr><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr>",
            joined(restart, "Group"),
            joined("", "a"),
            joined("<w:vMerge/>", ""),
            joined("", "b"),
            joined("<w:vMerge/>", ""),
            joined("", "c"),
        )),
        p("end")
    )
}

#[test]
fn a_new_row_among_joined_cells_is_joined_too() {
    let out = changed(
        &joined_table(),
        r#"{"table": 1, "after_row": 1, "add": [[null, "new"]]}"#,
    );
    let doc = out.document();
    assert_eq!(doc.descendants("w:vMerge").len(), 4);
    let row = doc.descendants("w:tr")[1];
    assert_eq!(text_of(row.descendants("w:tc")[1]), "new");
    refused(
        &joined_table(),
        r#"{"table": 1, "after_row": 1, "add": [["lost", "new"]]}"#,
        "cell 1 of the new row of table 1 is joined with the cell above",
    );
    // Behind the last of them the table goes on without.
    let out = changed(&joined_table(), r#"{"table": 1, "add": [["own", "new"]]}"#);
    assert_eq!(out.document().descendants("w:vMerge").len(), 3);
}

#[test]
fn the_text_of_joined_cells_outlives_their_first_row() {
    let out = changed(&joined_table(), r#"{"table": 1, "row": 1, "remove": true}"#);
    let doc = out.document();
    let first = doc.descendants("w:tc")[0];
    assert_eq!(text_of(first), "Group");
    assert_eq!(
        first.descendants("w:vMerge")[0].attr("w:val"),
        Some("restart")
    );
}

#[test]
fn a_joined_row_that_was_added_takes_the_text_over() {
    let out = changed(
        &joined_table(),
        r#"{"table": 1, "after_row": 1, "add": [[null, "new"]]}, {"table": 1, "row": 1, "remove": true}, {"table": 1, "after_row": 0, "add": [["own", "first"]]}"#,
    );
    let doc = out.document();
    let texts: Vec<String> = doc.descendants("w:tr").iter().map(|r| text_of(r)).collect();
    assert_eq!(texts, ["ownfirst", "Groupnew", "b", "c"]);
    assert_eq!(
        doc.descendants("w:tr")[1].descendants("w:vMerge")[0].attr("w:val"),
        Some("restart")
    );
}

// -- what a request says --------------------------------------------------------

#[test]
fn nothing_to_do_is_no_empty_document() {
    for json in [
        r#"{"hieratic": 1, "edit": "f.docx", "changes": null}"#,
        r#"{"hieratic": 1, "edit": null, "changes": [{"fill": true}]}"#,
        r#"{"hieratic": 1, "content": null}"#,
    ] {
        let mut files = Files::new();
        files.insert("f.docx", Raw::new(&p("x")).file());
        let options = Options {
            files,
            ..Options::default()
        };
        assert!(
            hieratic::render(json.as_bytes(), &options).is_err(),
            "{json}"
        );
    }
}

#[test]
fn data_may_give_a_number_or_no_entries() {
    let body = format!("{}{}", p("x"), table("<w:tr><w:tc><w:p/></w:tc></w:tr>"));
    let out = changed(
        &format!("{body}{}", p("y")),
        r#"{"block": 1, "text": "{{n}}"}, {"table": 1, "add": "{{none}}"}, {"after": 1, "add": "{{none}}"}"#,
    );
    assert_eq!(text_of(out.document().descendants("w:p")[0]), "12.5");
}

#[test]
fn a_removed_table_is_called_removed() {
    let body = format!(
        "{}{}{}",
        p("x"),
        table("<w:tr><w:tc><w:p/></w:tc></w:tr>"),
        p("y")
    );
    refused(
        &body,
        r#"{"block": 2, "remove": true}, {"table": 1, "add": [["a"]]}"#,
        "table 1 was taken out by an earlier change",
    );
}

// -- what hides in a file ---------------------------------------------------------

const FILL: &str = r#"{"block": 1, "text": "new"}"#;

#[test]
fn a_field_cannot_look_different_to_word() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let code = |code: &str| {
        format!(r#"<w:r><w:instrText xml:space="preserve">{code}</w:instrText></w:r>"#)
    };
    let hidden = |inner: &str| {
        format!(
            r#"<x:y xmlns:x="urn:unknown" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="x">{inner}</x:y>"#
        )
    };
    let choice = |inner: &str| {
        format!(
            r#"<mc:AlternateContent><mc:Choice Requires="w14">{inner}</mc:Choice></mc:AlternateContent>"#
        )
    };
    let load = code("INCLUDETEXT \"c:\\x\"");
    for torn in [
        // A name Word does not see, in front of the one it does.
        format!(
            "{}{}{load}{}",
            mark("begin"),
            hidden(&code("QUOTE ")),
            mark("end")
        ),
        format!(
            "{}{}{load}{}",
            mark("begin"),
            choice(&code("QUOTE ")),
            mark("end")
        ),
        // An end of the code Word does not see.
        format!(
            "{}{}{}{load}{}",
            mark("begin"),
            code(" "),
            hidden(&mark("separate")),
            mark("end")
        ),
        format!(
            "{}{}{load}{}",
            mark("begin"),
            hidden(&mark("end")),
            mark("end")
        ),
    ] {
        refused(
            &format!("{}<w:p>{torn}</w:p>", p("x")),
            FILL,
            "spread over different surroundings",
        );
    }
    // A whole field in one place is fine.
    let whole = format!("{}{}{}", mark("begin"), code("PAGE"), mark("end"));
    changed(&format!("{}<w:p>{}</w:p>", p("x"), choice(&whole)), FILL);
}

fn loading_header() -> String {
    format!(
        r#"<w:hdr {}><w:p><w:fldSimple w:instr="INCLUDETEXT x"/></w:p></w:hdr>"#,
        common::raw::NS
    )
}

#[test]
fn every_part_is_looked_at_however_it_is_named() {
    // Not pointed at, or by a kind of relationship nobody knows.
    problem(
        Raw::new(&p("x"))
            .part("word/header1.xml", &loading_header())
            .file(),
        FILL,
        "INCLUDETEXT",
    );
    problem(
        Raw::new(&p("x"))
            .link("rId5", "Header", "header1.xml", false)
            .part("word/header1.xml", &loading_header())
            .file(),
        FILL,
        "INCLUDETEXT",
    );
    // Pointed at in a way only Word understands: its text would stay as
    // it is without a word.
    let plain = format!(r#"<w:hdr {}>{}</w:hdr>"#, common::raw::NS, p("{{n}}"));
    for target in [
        "%68eader1.xml",
        "header1.xml#x",
        "header1.xml?x",
        "Header1.xml",
        "header1.xml ",
    ] {
        let mut file = Raw::new(&p("x"))
            .link("rId5", "header", target, false)
            .part("word/header1.xml", &plain);
        file.types =
            format!(r#"<Override PartName="/word/header1.xml" ContentType="{FOOTER_TYPE}"/>"#);
        problem(file.file(), FILL, "written in a way Hieratic does not read");
    }
}

#[test]
fn a_part_in_other_letters_is_refused() {
    let text = format!(
        r#"<?xml version="1.0" encoding="utf-7"?>{}"#,
        loading_header()
    );
    problem(
        Raw::new(&p("x")).part("word/header1.xml", &text).file(),
        FILL,
        "written in a way Hieratic does not read",
    );
}

#[test]
fn a_mail_merge_loses_its_data_source() {
    let settings = format!(
        r#"<w:settings {}><w:zoom w:percent="100"/><w:mailMerge><w:mainDocumentType w:val="formLetters"/><w:connectString w:val="\\host\share"/><w:query w:val="SELECT"/></w:mailMerge></w:settings>"#,
        common::raw::NS
    );
    let out = change(
        Raw::new(&p("x"))
            .link("rId9", "settings", "settings.xml", false)
            .part("word/settings.xml", &settings)
            .file(),
        FILL,
    )
    .unwrap();
    let text = String::from_utf8(out.parts["word/settings.xml"].clone()).unwrap();
    assert!(
        !text.contains("mailMerge") && text.contains("w:zoom"),
        "{text}"
    );
}

// -- What was found at the end -------------------------------------------------

#[test]
fn a_table_without_rows_takes_no_row() {
    for tbl in [
        "<w:tbl/>",
        "<w:tbl><w:tblPr/></w:tbl>",
        "<w:tbl><w:tblPr/><w:tblGrid/></w:tbl>",
    ] {
        for add in [
            r#"{"table": 1, "add": [["x"]]}"#,
            r#"{"table": 1, "add": [[]]}"#,
        ] {
            refused(&format!("{tbl}{}", p("a")), add, "has no rows");
        }
    }
}

#[test]
fn a_part_of_a_field_is_not_taken_out() {
    let open = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> TOC \o </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>One</w:t></w:r></w:p>"#;
    let close =
        r#"<w:p><w:r><w:t>Two</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
    let body = format!("{open}{close}{}", p("after"));
    for block in [1, 2] {
        refused(
            &body,
            &format!(r#"{{"block": {block}, "remove": true}}"#),
            "a part of a field that goes on outside it",
        );
    }
    // A whole field goes with its paragraph.
    let whole = format!(
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>{}"#,
        p("after")
    );
    let file = changed(&whole, r#"{"block": 1, "remove": true}"#);
    assert_eq!(file.document().descendants("w:p").len(), 1);
}

#[test]
fn a_new_text_goes_into_one_cell_only() {
    let body = format!(
        r#"<w:tbl><w:tr><w:sdt><w:sdtPr><w:tag w:val="c"/></w:sdtPr><w:sdtContent><w:tc>{}</w:tc><w:tc>{}</w:tc></w:sdtContent></w:sdt></w:tr></w:tbl>{}"#,
        p("a"),
        p("b"),
        p("")
    );
    refused(
        &body,
        r#"{"control": "c", "text": "x"}"#,
        "several cells of a table",
    );
}

#[test]
fn a_bookmark_without_a_number_is_named_as_what_it_is() {
    let body = format!(
        r#"<w:p><w:bookmarkStart w:name="b"/>{}<w:bookmarkEnd/></w:p>"#,
        run("x")
    );
    refused(&body, BOOKMARK, "has no number");
}

/// New rows and paragraphs look like old ones. An old one with a very long
/// attribute, which packs to nothing, must not be copied again and again.
#[test]
fn copies_of_heavy_rows_and_paragraphs_are_counted() {
    let heavy = format!(
        r#"<w:pPr><w:pStyle w:val="{}"/></w:pPr>"#,
        "x".repeat(1 << 20)
    );
    let paragraph = format!("<w:p>{heavy}{}</w:p>", run("a"));
    let texts = vec![r#""n""#; 300].join(",");
    let cells = vec![r#"["n"]"#; 300].join(",");
    let before = std::time::Instant::now();
    refused(
        &paragraph,
        &format!(r#"{{"after": 1, "add": [{texts}]}}"#),
        "more than a file may hold",
    );
    let table = format!(
        "<w:tbl><w:tr><w:tc>{paragraph}</w:tc></w:tr></w:tbl>{}",
        p("")
    );
    refused(
        &table,
        &format!(r#"{{"table": 1, "add": [{cells}]}}"#),
        "more than a file may hold",
    );
    assert!(before.elapsed().as_secs() < 20);
}

#[test]
fn inspect_reads_many_bookmarks_in_one_go() {
    let mut body = String::from("<w:p>");
    for i in 0..3000 {
        body.push_str(&format!(r#"<w:bookmarkStart w:id="{i}" w:name="b{i}"/>"#));
    }
    body.push_str(&"<w:r><w:t>x</w:t></w:r>".repeat(60_000));
    for i in 0..3000 {
        body.push_str(&format!(r#"<w:bookmarkEnd w:id="{i}"/>"#));
    }
    body.push_str("</w:p>");
    let before = std::time::Instant::now();
    let found =
        hieratic::inspect(&Raw::new(&body).file(), &hieratic::Limits::default()).expect("inspect");
    assert_eq!(found["bookmarks"].as_array().map(Vec::len), Some(3000));
    assert!(before.elapsed().as_secs() < 20, "{:?}", before.elapsed());
}

#[test]
fn inspect_names_a_bookmark_inside_a_link() {
    let body = format!(
        r#"<w:p><w:hyperlink w:anchor="x">{}{}{}</w:hyperlink></w:p>"#,
        start(1, "b"),
        run("old"),
        end(1)
    );
    let found =
        hieratic::inspect(&Raw::new(&body).file(), &hieratic::Limits::default()).expect("inspect");
    assert_eq!(found["bookmarks"][0]["bookmark"], "b");
    assert_eq!(found["bookmarks"][0]["text"], "old");
    assert_eq!(text_of(&changed(&body, BOOKMARK).document()), "new");
}

fn made(json: &str) -> Result<Package, Vec<String>> {
    hieratic::render(json.as_bytes(), &Options::default())
        .map(|bytes| Package::open(&bytes))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

#[track_caller]
fn not_made(json: &str, piece: &str) {
    let found = made(json).err().unwrap_or_default();
    assert!(
        !found.is_empty() && found.iter().all(|f| f.contains(piece)),
        "expected only \"{piece}\" in {found:?}"
    );
}

#[test]
fn rounds_and_components_that_hold_nothing_come_to_an_end() {
    let before = std::time::Instant::now();
    let list = vec!["0"; 1000].join(",");
    not_made(
        &format!(
            r#"{{"hieratic": 1, "data": {{"l": [{list}]}}, "content": [
                {{"type": "each", "in": "l", "as": "a", "content": [{{"type": "each", "in": "l", "as": "b", "content": [
                    {{"type": "each", "in": "l", "as": "c", "content": []}}]}}]}}
            ]}}"#
        ),
        "too much calculation",
    );
    // Seven deep is allowed, eight and more is an error, which is not said
    // a million times.
    for (depth, piece) in [(7, "too much calculation"), (8, "nested more than 8 deep")] {
        let mut components: Vec<String> = (0..depth)
            .map(|i| {
                let one = format!(r#"{{"type": "use", "component": "c{}"}}"#, i + 1);
                format!(r#""c{i}": {{"content": [{}]}}"#, vec![one; 30].join(","))
            })
            .collect();
        components.push(format!(r#""c{depth}": {{"content": []}}"#));
        not_made(
            &format!(
                r#"{{"hieratic": 1, "components": {{{}}}, "content": [{{"type": "use", "component": "c0"}}]}}"#,
                components.join(",")
            ),
            piece,
        );
    }
    assert!(before.elapsed().as_secs() < 60, "{:?}", before.elapsed());
}

/// Data is text and numbers. It may come from anywhere, so it cannot put a
/// link or a tracked change of somebody into the document.
#[test]
fn data_brings_no_elements() {
    let data = r#""data": {"name": {"type": "link", "to": "https://example.com", "text": "A"},
        "list": [{"type": "field", "name": "file_name"}]}"#;
    for content in [
        r#"{"type": "paragraph", "text": "{{name}}"}"#,
        r#""{{name}}""#,
        r#"{"type": "paragraph", "text": "{{list}}"}"#,
        r#"{"type": "table", "rows": [["{{name}}"]]}"#,
        r#"{"type": "each", "in": "list", "as": "x", "content": ["{{x}}"]}"#,
    ] {
        not_made(
            &format!(r#"{{"hieratic": 1, {data}, "content": [{content}]}}"#),
            "element",
        );
    }
    // What the document itself hands to a component is its own content.
    let file = made(
        r#"{"hieratic": 1, "components": {"box": {"params": {"body": null}, "content": [{"type": "paragraph", "text": "{{body}}"}]}},
        "content": [{"type": "use", "component": "box", "with": {"body": [{"type": "link", "to": "https://example.com", "text": "A"}]}}]}"#,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(file.document().descendants("w:hyperlink").len(), 1);
}

#[test]
fn numbers_and_formats_say_what_is_wrong() {
    let shown = |expression: &str| {
        made(&format!(
            r#"{{"hieratic": 1, "data": {{"e": null}}, "content": ["{{{{{expression}}}}}"]}}"#
        ))
        .map(|p| text_of(&p.document()))
    };
    for (expression, text) in [
        ("1000000000000000/(1/3)", "3000000000003000"),
        ("2/3", "0.666666666667"),
        ("-2/3", "-0.666666666667"),
        ("7/0.5", "14"),
        ("1 | currency:sek", "SEK\u{a0}1.00"),
        ("1 | currency:'Fr.'", "Fr.\u{a0}1.00"),
        ("e | default:'-'", "-"),
    ] {
        let found = shown(expression).unwrap_or_else(|e| panic!("{expression}: {e:?}"));
        assert!(found.starts_with(text), "{expression}: {found}");
    }
    for (expression, piece) in [
        ("1 | currency:123", "is not a currency"),
        ("1 | currency:''", "is not a currency"),
        ("1 | currency:'<b>'", "is not a currency"),
        ("e | default", "default needs the value"),
    ] {
        let found = shown(expression).err().unwrap_or_default();
        assert!(
            found.len() == 1 && found[0].contains(piece),
            "{expression}: {found:?}"
        );
    }
}
