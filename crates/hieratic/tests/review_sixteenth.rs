//! The findings of the sixteenth review: what the report on accessibility
//! passes over, tables that would touch once changes are settled, the space
//! around blocks, rooms in grids, and fields of other programs.

mod common;

use common::{Package, in_part, problems};
use hieratic::{Files, Options};

const DOCUMENT: &str = "word/document.xml";

fn made(json: &str) -> Vec<u8> {
    hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn try_edit(file: &[u8], rest: &str) -> Result<Vec<u8>, String> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options).map_err(|e| e.to_string())
}

#[track_caller]
fn edit(file: &[u8], rest: &str) -> Vec<u8> {
    let out = try_edit(file, rest).unwrap_or_else(|e| panic!("{e}"));
    Package::open(&out).assert_sound();
    out
}

#[track_caller]
fn settled(file: &[u8], how: &str) -> Vec<u8> {
    edit(file, &format!(r#""changes": [{{{how}}}]"#))
}

#[track_caller]
fn fill(file: &[u8], data: &str) -> Vec<u8> {
    edit(
        file,
        &format!(r#""data": {data}, "changes": [{{"fill": true}}]"#),
    )
}

fn with_body(body: &str) -> Vec<u8> {
    let file = made(r#"{"hieratic": 1, "content": ["x"]}"#);
    in_part(&file, DOCUMENT, |text| {
        let start = text.find("<w:body>").unwrap() + "<w:body>".len();
        let end = text.rfind("<w:sectPr").unwrap();
        format!("{}{body}{}", &text[..start], &text[end..])
    })
}

fn body(file: &[u8]) -> String {
    let p = Package::open(file);
    let text = String::from_utf8(p.parts[DOCUMENT].clone()).unwrap();
    let start = text.find("<w:body>").unwrap() + "<w:body>".len();
    let end = text.rfind("<w:sectPr").unwrap();
    text[start..end].replace(" xml:space=\"preserve\"", "")
}

fn texts(file: &[u8]) -> Vec<String> {
    Package::open(file).paragraphs()
}

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn run(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

fn sign(kind: &str) -> String {
    format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#)
}

fn code(text: &str) -> String {
    format!("<w:r><w:instrText>{text}</w:instrText></w:r>")
}

/// A field with a run for each of its pieces.
fn field(text: &str, shown: &str) -> String {
    let (begin, separate, end) = (sign("begin"), sign("separate"), sign("end"));
    format!("{begin}{}{separate}{shown}{end}", code(text))
}

fn change(kind: &str, inner: &str) -> String {
    format!(r#"<w:{kind} w:id="5" w:author="Bob">{inner}</w:{kind}>"#)
}

fn chart_with(file: &[u8], change: impl Fn(&str) -> String) -> Vec<u8> {
    in_part(file, "word/charts/chart1.xml", change)
}

/// The one chart that is left.
fn chart_of(file: &[u8]) -> String {
    let p = Package::open(file);
    let mut all = p
        .parts
        .iter()
        .filter(|(n, _)| n.starts_with("word/charts/chart"));
    let found = String::from_utf8(all.next().expect("a chart").1.clone()).unwrap();
    assert!(all.next().is_none(), "several charts");
    found
}

fn cut_out(text: &str, start: &str, end: &str) -> (usize, usize) {
    let from = text.find(start).unwrap_or_else(|| panic!("{start}"));
    (from, from + text[from..].find(end).unwrap() + end.len())
}

fn content(json: &str) -> Vec<u8> {
    let file = made(&format!(r#"{{"hieratic": 1, "content": {json}}}"#));
    Package::open(&file).assert_sound();
    file
}

/// The kinds of the findings, without the title, which none of these files has.
fn found(file: &[u8]) -> Vec<String> {
    let found =
        hieratic::accessibility(file, &Default::default()).unwrap_or_else(|e| panic!("{e}"));
    let kinds = found.as_array().unwrap().iter();
    kinds
        .map(|f| f["kind"].as_str().unwrap().to_owned())
        .filter(|k| !matches!(k.as_str(), "title" | "language"))
        .collect()
}

fn with_styles(file: &[u8], styles: &str) -> Vec<u8> {
    in_part(file, "word/styles.xml", |text| {
        text.replace("</w:styles>", &format!("{styles}</w:styles>"))
    })
}

const HEAD: &str =
    r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>T</w:t></w:r></w:p>"#;
const LINES: &str = r#"<w:top w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/>"#;

fn table(props: &str, cell: &str, row: &str) -> String {
    let cells = |a: &str| format!("<w:tc><w:tcPr>{cell}</w:tcPr>{}</w:tc>", p(a)).repeat(2);
    let row = |a: &str| format!("<w:tr><w:trPr>{row}</w:trPr>{}</w:tr>", cells(a));
    format!(
        r#"<w:tbl><w:tblPr>{props}</w:tblPr><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid>{}{}</w:tbl><w:p/>"#,
        row("a"),
        row("b")
    )
}

// 1
#[test]
fn what_is_deleted_is_no_fault() {
    let gone = r#"<w:del w:id="5" w:author="B"><w:r><w:delText>Gone</w:delText></w:r></w:del>"#;
    let moved = change("moveFrom", &run("Gone"));
    let heading = |inner: &str| {
        format!(r#"{HEAD}<w:p><w:pPr><w:pStyle w:val="Heading3"/></w:pPr>{inner}</w:p>"#)
    };
    assert_eq!(found(&with_body(&heading(""))), ["heading"]);
    assert!(found(&with_body(&heading(gone))).is_empty());
    assert!(found(&with_body(&heading(&moved))).is_empty());
    let link = |inner: &str| {
        format!(r#"{HEAD}<w:p><w:hyperlink w:anchor="a">{inner}</w:hyperlink></w:p>"#)
    };
    assert_eq!(found(&with_body(&link(""))), ["link"]);
    assert!(found(&with_body(&link(gone))).is_empty());
    let style = r#"<w:tblStyle w:val="TableGrid"/>"#;
    let out = r#"<w:del w:id="1" w:author="B"/>"#;
    let rows = |row: &str| with_body(&format!("{HEAD}{}", table(style, "", row)));
    assert_eq!(found(&rows("")), ["table"]);
    assert!(found(&rows(out)).is_empty());
}

// 2
#[test]
fn lines_make_a_table_wherever_they_come_from() {
    let with = |props: &str, cell: &str| with_body(&format!("{HEAD}{}", table(props, cell, "")));
    let cells = format!("<w:tcBorders>{LINES}</w:tcBorders>");
    assert_eq!(found(&with("", &cells)), ["table"]);
    assert!(found(&with("", "")).is_empty());
    let style = |id: &str, more: &str, lines: &str| {
        format!(
            r#"<w:style w:type="table" w:customStyle="1" {more} w:styleId="{id}"><w:name w:val="{id}"/><w:tblPr>{lines}</w:tblPr></w:style>"#
        )
    };
    let lines = format!("<w:tblBorders>{LINES}</w:tblBorders>");
    let usual = style("Usual", r#"w:default="1""#, &lines);
    assert_eq!(found(&with_styles(&with("", ""), &usual)), ["table"]);
    let bare = style("Bare", "", "");
    let named = with(r#"<w:tblStyle w:val="Bare"/>"#, "");
    assert!(found(&with_styles(&named, &bare)).is_empty());
    // What says that it has no lines is there for the layout.
    let cards = content(
        r#"[{"type": "heading", "text": "T"}, {"type": "grid", "column_gutter": "5pt", "row_gutter": "5pt", "stroke": "1pt", "rows": [["a", "b"], ["c", "d"]]}]"#,
    );
    assert!(found(&cards).is_empty());
}

// 3
#[test]
fn tables_stay_apart_whatever_is_accepted() {
    let touching = |file: &[u8]| body(file).contains("</w:tbl><w:tbl>");
    let t = r#"{"type": "table", "rows": [["1"]]}"#;
    let i = r#"{"type": "inserted", "content": ["I"]}"#;
    let d = r#"{"type": "deleted", "content": ["D"]}"#;
    for json in [
        format!(r#"[{{"type": "quote", "content": [{t}, {i}]}}, {t}]"#),
        format!(r#"[{{"type": "list", "items": [[{t}, {i}]]}}, {t}]"#),
        format!(
            r#"[{{"type": "terms", "items": [{{"term": "x", "description": [{t}, {i}]}}]}}, {t}]"#
        ),
        format!(r#"[{t}, {i}, {{"type": "quote", "content": [{t}]}}]"#),
        format!(r#"[{t}, {{"type": "list", "items": [[{i}]]}}, {t}]"#),
        format!(r#"[{t}, {d}, {{"type": "figure", "content": [{t}], "caption": "c"}}]"#),
        format!(
            r#"[{{"type": "figure", "content": [{t}, {i}], "caption": "c", "caption_position": "top"}}, {t}]"#
        ),
        format!(r#"[{t}, {i}, {d}, {t}, {d}, {t}]"#),
        format!(r#"[{t}, {{"type": "deleted", "content": ["a", {t}]}}, {d}, {t}]"#),
        format!(r#"[{t}, {{"type": "control", "content": [{i}]}}, {t}]"#),
    ] {
        let file = content(&json);
        assert!(!touching(&file), "{json}");
        for how in [r#""accept": true"#, r#""reject": true"#] {
            assert!(!touching(&settled(&file, how)), "{json} {how}");
        }
    }
    // A paragraph that stays is enough.
    let file = content(&format!(r#"[{t}, {i}, "x", {t}, "end"]"#));
    assert!(!body(&file).contains(r#"w:lineRule="exact""#));
}

// 4
#[test]
fn the_space_below_a_block_is_kept() {
    let block = r#"{"type": "block", "content": "B", "below": "100pt"}"#;
    for next in [
        r#"{"type": "heading", "text": "H"}"#,
        r#"{"type": "heading", "text": "H", "above": "3pt"}"#,
        r#"{"type": "equation", "tex": "x"}"#,
        r#"{"type": "divider"}"#,
        r#"{"type": "figure", "content": [{"type": "table", "rows": [["1"]]}], "caption": "c", "caption_position": "top"}"#,
        r#""text""#,
        r#"{"type": "space", "amount": "5pt"}"#,
    ] {
        let x = body(&content(&format!("[{block}, {next}]")));
        assert!(x.contains(r#"w:before="2000""#), "{next}: {x}");
    }
    for (next, height) in [
        (r#"{"type": "toc"}"#, 2000),
        (
            r#"{"type": "equation", "tex": "x", "numbering": "(1)"}"#,
            2000,
        ),
        (
            r#"{"type": "block", "content": "C", "above": "40pt"}"#,
            1200,
        ),
        (r#"{"type": "block", "content": "C"}"#, 2000),
    ] {
        let x = body(&content(&format!("[{block}, {next}]")));
        let gap = format!(r#"w:line="{height}" w:lineRule="exact""#);
        assert!(x.contains(&gap), "{next}: {x}");
    }
    // The larger one of two counts, and what nobody asked for does not.
    let x = body(&content(
        r#"[{"type": "block", "content": "B", "below": "5pt"}, {"type": "heading", "text": "H"}]"#,
    ));
    assert!(!x.contains("w:before"), "{x}");
    let x = body(&content(
        r#"[{"type": "block", "content": "B"}, {"type": "divider"}]"#,
    ));
    assert!(x.contains(r#"w:before="0""#), "{x}");
}

fn widths(x: &str, name: &str) -> Vec<i32> {
    let mark = format!("<w:{name} w:w=\"");
    x.split(&mark)
        .skip(1)
        .map(|r| r[..r.find('"').unwrap()].parse().unwrap())
        .collect()
}

// 5, 6
#[test]
fn coloured_grids_are_as_wide_as_plain_ones() {
    let grid = |more: &str| {
        body(&content(&format!(
            r#"[{{"type": "grid", "column_gutter": "20pt", "rows": [["a", "b"]], {more}}}]"#
        )))
    };
    let fill = r##""fill": "#eeeeee", "##;
    let share = r#""columns": ["30%", "70%"], "width": "100%""#;
    let sum = |x: &str| widths(x, "gridCol").iter().sum::<i32>();
    let (plain, coloured) = (grid(share), grid(&format!("{fill}{share}")));
    assert!((sum(&plain) - sum(&coloured)).abs() <= 3);
    let x = grid(&format!(r#"{fill}"width": "auto""#));
    assert_eq!(
        x.matches(r#"<w:tcW w:w="0" w:type="auto"/>"#).count(),
        2,
        "{x}"
    );
}

// 7, 15
#[test]
fn the_room_between_rows_is_there_when_both_are() {
    let rows = |changes: &[&str]| {
        let rows: Vec<String> = changes
            .iter()
            .map(|c| match *c {
                "" => r#"["r"]"#.to_owned(),
                c => format!(r#"{{"cells": ["r"], "change": "{c}"}}"#),
            })
            .collect();
        content(&format!(
            r##"[{{"type": "grid", "row_gutter": "6pt", "fill": "#eeeeee", "rows": [{}]}}, "end"]"##,
            rows.join(",")
        ))
    };
    let (i, d) = ("inserted", "deleted");
    for changes in [
        &[d, i][..],
        &[i, d, i],
        &[d, d, i, i],
        &[i, "", d, "", i, d],
        &[d, "", ""],
    ] {
        let file = rows(changes);
        for (how, gone) in [(r#""accept": true"#, d), (r#""reject": true"#, i)] {
            let left = changes.iter().filter(|c| **c != gone).count();
            let x = body(&settled(&file, how));
            assert_eq!(
                x.matches("<w:tr>").count(),
                2 * left - 1,
                "{changes:?} {how}"
            );
        }
    }
    // The room below a header that is repeated is repeated with it.
    let x = body(&content(
        r##"[{"type": "grid", "row_gutter": "6pt", "fill": "#eeeeee", "header": [["h"]], "rows": [["a"], ["b"]]}]"##,
    ));
    assert_eq!(x.matches("<w:tblHeader/>").count(), 2);
    assert_eq!(x.matches("<w:tr>").count(), 5);
}

#[track_caller]
fn refused(json: &str, path: &str, message: &str) {
    let found = problems(&format!(r#"{{"hieratic": 1, "content": [{json}]}}"#));
    assert!(
        found
            .iter()
            .any(|p| p.contains(path) && p.contains(message)),
        "{found:?}"
    );
}

// 8, 9, 12
#[test]
fn what_has_no_place_is_refused() {
    for (more, name) in [
        (r#""drop_cap": true"#, "drop_cap"),
        (r#""first_line_indent": "1cm""#, "first_line_indent"),
    ] {
        refused(
            &format!(
                r#"{{"type": "terms", "items": [{{"term": "t", "description": [{{"type": "paragraph", "text": "b", {more}}}]}}]}}"#
            ),
            "/content/0/items/0/description",
            name,
        );
    }
    for tag in ["pagebreak", "colbreak"] {
        let it = format!(r#"{{"type": "{tag}"}}"#);
        for json in [
            format!(r#"{{"type": "block", "content": ["a", {it}]}}"#),
            format!(r#"{{"type": "pad", "content": ["a", {it}]}}"#),
            format!(r#"{{"type": "stack", "items": ["a", {it}]}}"#),
            format!(r#"{{"type": "grid", "rows": [[[{it}]]]}}"#),
            format!(r#"{{"type": "table", "rows": [[[{{"type": "quote", "content": [{it}]}}]]]}}"#),
        ] {
            refused(&json, "/content/0", "has no place in a table");
        }
    }
}

// 10
#[test]
fn a_text_box_is_as_high_as_the_block_in_it() {
    let height = |inner: &str| -> i64 {
        let x = body(&content(&format!(
            r#"[{{"type": "textbox", "width": "8cm", "content": [{inner}]}}]"#
        )));
        let at = x.find(r#" cy=""#).unwrap() + 5;
        x[at..at + x[at..].find('"').unwrap()].parse().unwrap()
    };
    let lines = vec![r#""line""#; 20].join(",");
    let (plain, boxed) = (
        height(&lines),
        height(&format!(r#"{{"type": "block", "content": [{lines}]}}"#)),
    );
    assert!((plain - boxed).abs() < plain / 5, "{plain} {boxed}");
    let tall = height(r#"{"type": "block", "content": "a", "height": "300pt"}"#);
    assert!(tall > 300 * 12_700, "{tall}");
}

// 11, 15
#[test]
fn sizes_stay_within_what_word_knows_and_heights_mean_the_whole_row() {
    let x = body(&content(
        r#"[{"type": "grid", "row_gutter": "1584pt", "inset": "1584pt", "rows": [{"cells": ["a"], "height": "1584pt"}, ["b"]]},
            {"type": "terms", "indent": "1584pt", "hanging_indent": "1584pt", "items": [{"term": "a", "description": "b"}]}]"#,
    ));
    let numbers = x
        .split(['"', ' '])
        .filter_map(|w| w.parse::<i64>().ok())
        .max();
    assert!(numbers <= Some(31_680), "{numbers:?}");
    // Word adds the distance at the bottom to an exact height, and both to
    // a least one.
    let height = |json: &str| {
        let x = body(&content(&format!("[{json}]")));
        let at = x.find("<w:trHeight w:val=\"").unwrap() + 19;
        x[at..at + x[at..].find('"').unwrap()]
            .parse::<i32>()
            .unwrap()
    };
    let block = |more: &str| {
        height(&format!(
            r#"{{"type": "block", "content": "a", "height": "60pt", "inset": {{"top": "20pt", "bottom": "10pt"}}{more}}}"#
        ))
    };
    assert_eq!(block(""), 600);
    assert_eq!(block(r#", "clip": true"#), 1000);
}

// 14
#[test]
fn a_leader_is_a_tab_to_everybody() {
    let file = content(
        r#"[{"type": "paragraph", "indent": "1cm", "text": ["Soup", {"type": "repeat", "content": "."}, "4.50"]}]"#,
    );
    assert_eq!(texts(&file).len(), 1);
    let seen = hieratic::inspect(&file, &Default::default())
        .unwrap()
        .to_string();
    assert!(seen.contains(r#"Soup\t4.50"#), "{seen}");
    let x = body(&edit(
        &file,
        r#""changes": [{"block": 1, "text": "Tea\t2.50"}]"#,
    ));
    assert!(x.contains(r#"w:leader="dot"/><w:t>2.50"#), "{x}");
    assert!(!x.contains("<w:tab/>"));
    edit(&file, r#""changes": [{"block": 1, "text": "Tea"}]"#);
}

// 16
#[test]
fn links_that_are_fields_are_read() {
    let simple = |text: &str| {
        format!(
            r#"{HEAD}<w:p><w:fldSimple w:instr=" HYPERLINK &quot;https://a.b&quot; ">{}</w:fldSimple></w:p>"#,
            run(text)
        )
    };
    let parts = |text: &str| {
        format!(
            "{HEAD}<w:p>{}</w:p>",
            field(r#" HYPERLINK "https://a.b/" "#, &run(text))
        )
    };
    for text in ["here", "Click here", ""] {
        assert_eq!(found(&with_body(&simple(text))), ["link"], "{text}");
        assert_eq!(found(&with_body(&parts(text))), ["link"], "{text}");
    }
    assert!(found(&with_body(&parts("the prices of 2026"))).is_empty());
    let page = format!("{HEAD}<w:p>{}</w:p>", field(" PAGEREF x ", &run("here")));
    assert!(found(&with_body(&page)).is_empty());
}

// 17
#[test]
fn text_a_style_hides_is_not_looked_at() {
    let white = |style: &str| {
        with_body(&format!(
            r#"{HEAD}<w:p><w:r><w:rPr>{style}<w:color w:val="FFFFFF"/></w:rPr><w:t>hid</w:t></w:r></w:p>"#
        ))
    };
    let hides = r#"<w:style w:type="character" w:styleId="V"><w:name w:val="V"/><w:rPr><w:vanish/></w:rPr></w:style>"#;
    let named = r#"<w:rStyle w:val="V"/>"#;
    assert_eq!(found(&with_styles(&white(""), hides)), ["contrast"]);
    assert!(found(&with_styles(&white(named), hides)).is_empty());
}

// 18
#[test]
fn an_axis_that_was_cut_off_stays_so() {
    let file = made(
        r#"{"hieratic": 1, "content": [{"type": "chart", "kind": "line", "labels": ["a", "b"], "series": [{"name": "N", "values": [1, 2]}]}]}"#,
    );
    let file = chart_with(&file, |text| {
        let text = text.replace("c:catAx>", "c:dateAx>");
        let (from, to) = cut_out(&text, "<c:dateAx>", "</c:dateAx>");
        let axis = text[from..to].replace(
            r#"<c:orientation val="minMax"/>"#,
            r#"<c:orientation val="minMax"/><c:max val="46023"/><c:min val="46023"/>"#,
        );
        let text = format!("{}{axis}{}", &text[..from], &text[to..]);
        let (from, to) = cut_out(&text, "<c:cat>", "</c:cat>");
        format!(
            r#"{}<c:cat><c:numLit><c:formatCode>d.m.yyyy</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>46023</c:v></c:pt><c:pt idx="1"><c:v>46024</c:v></c:pt></c:numLit></c:cat>{}"#,
            &text[..from],
            &text[to..]
        )
    });
    let cut = |changes: &str| {
        let out = edit(&file, &format!(r#""changes": [{{"chart": 1, {changes}}}]"#));
        chart_of(&out).contains(r#"<c:max val="46023"/>"#)
    };
    assert!(cut(r#""series": [[3, 4]]"#));
    assert!(!cut(
        r#""labels": ["2026-01-01", "2026-04-01"], "series": [[1, 2]]"#
    ));
}

// 19
#[test]
fn merge_fields_are_found_in_any_spelling() {
    let merge = |code_: &str| {
        let shown = run("old");
        with_body(&format!("<w:p>{}</w:p>", field(code_, &shown)))
    };
    for (code_, data) in [
        (" MERGEFIELD Adr.Ort ", r#"{"adr": {"Ort": "Ulm"}}"#),
        (" MERGEFIELD adr.ort ", r#"{"Adr": {"Ort": "Ulm"}}"#),
        (
            " MERGEFIELD Adr.First_Line ",
            r#"{"adr": {"first_line": "Ulm"}}"#,
        ),
        (r" MERGEFIELD Ort \*MERGEFORMAT ", r#"{"Ort": "Ulm"}"#),
    ] {
        assert_eq!(texts(&fill(&merge(code_), data)), ["Ulm"], "{code_}");
    }
    let refused = |code_: &str| {
        try_edit(
            &merge(code_),
            r#""data": {"Ort": "Ulm"}, "changes": [{"fill": true}]"#,
        )
        .expect_err(code_)
    };
    // Both ways to write it are told the same.
    assert_eq!(
        refused(r" MERGEFIELD Ort \*Upper "),
        refused(r" MERGEFIELD Ort \* Upper ")
    );
}
