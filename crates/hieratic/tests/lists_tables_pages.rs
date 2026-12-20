//! Lists, tables and page setup.

mod common;

use common::{render, render_content};
use hieratic::xml::Element;

fn val<'a>(e: &'a Element, name: &str) -> Option<&'a str> {
    e.child(name).and_then(|c| c.attr("w:val"))
}

fn num_of(p: &Element) -> Option<(String, String)> {
    let num = p.child("w:pPr")?.child("w:numPr")?;
    Some((
        val(num, "w:numId")?.to_owned(),
        val(num, "w:ilvl").unwrap_or("0").to_owned(),
    ))
}

#[test]
fn lists_are_real_numbering() {
    let p = render_content(
        r#"[{"type": "list", "items": ["a", ["b", {"type": "enum", "numbering": "(i)", "start": 3, "items": ["b1", ["b2", "more"]]}], "c"]},
            {"type": "enum", "items": ["one", "two"]},
            {"type": "enum", "items": ["again"]},
            {"type": "list", "marker": ["*", "+"], "tight": false, "items": [["x", {"type": "list", "items": ["y"]}]]}]"#,
    );
    let doc = p.document();
    let ps = doc.descendants("w:p");
    let nums: Vec<_> = ps.iter().map(|p| num_of(p)).collect();
    let n = |i: usize| nums[i].clone().unwrap();
    // a, b, c share a list; b1 and b2 are its second level.
    assert_eq!(n(0), n(1));
    assert_eq!(n(2), (n(0).0, "1".into()));
    assert_eq!(n(3), n(2));
    assert!(
        nums[4].is_none(),
        "a second paragraph in an item has no number"
    );
    assert_eq!(n(5), n(0));
    // Each numbered list counts for itself.
    assert_ne!(n(6).0, n(0).0);
    assert_eq!(n(6), n(7));
    assert_ne!(n(8).0, n(6).0);
    // The second paragraph of an item is indented to the text of the item.
    let numbering = p.xml("word/numbering.xml");
    let num = |id: &str| {
        numbering
            .elements()
            .find(|e| e.name == "w:num" && e.attr("w:numId") == Some(id))
            .unwrap()
    };
    let lvl = |id: &str, l: usize| {
        let a = val(num(id), "w:abstractNumId").unwrap();
        numbering
            .elements()
            .find(|e| e.name == "w:abstractNum" && e.attr("w:abstractNumId") == Some(a))
            .unwrap()
            .elements()
            .filter(|e| e.name == "w:lvl")
            .nth(l)
            .unwrap()
    };
    let first = n(0).0;
    assert_eq!(val(lvl(&first, 0), "w:numFmt"), Some("bullet"));
    assert_eq!(val(lvl(&first, 1), "w:numFmt"), Some("lowerRoman"));
    assert_eq!(val(lvl(&first, 1), "w:lvlText"), Some("(%2)"));
    assert_eq!(val(lvl(&first, 1), "w:start"), Some("3"));
    let text_at = lvl(&first, 1)
        .child("w:pPr")
        .unwrap()
        .child("w:ind")
        .unwrap()
        .attr("w:left")
        .unwrap();
    assert_eq!(
        ps[4]
            .child("w:pPr")
            .unwrap()
            .child("w:ind")
            .unwrap()
            .attr("w:left"),
        Some(text_at)
    );
    assert_eq!(val(lvl(&n(6).0, 0), "w:lvlText"), Some("%1."));
    // The two numbered lists look the same and share a definition, but
    // each starts counting at one.
    assert_eq!(
        val(num(&n(6).0), "w:abstractNumId"),
        val(num(&n(8).0), "w:abstractNumId")
    );
    let again = num(&n(8).0).child("w:lvlOverride").unwrap();
    assert_eq!(val(again, "w:startOverride"), Some("1"));
    assert_eq!(val(lvl(&n(9).0, 0), "w:lvlText"), Some("*"));
    assert_eq!(val(lvl(&n(9).0, 1), "w:lvlText"), Some("+"));
    // Tight lists drop the space between items.
    assert!(
        ps[0]
            .child("w:pPr")
            .unwrap()
            .child("w:contextualSpacing")
            .is_some()
    );
    assert!(
        ps[9]
            .child("w:pPr")
            .unwrap()
            .child("w:contextualSpacing")
            .is_none()
    );
}

#[test]
fn a_nested_list_of_another_shape_gets_its_own_definition() {
    let p = render_content(
        r#"[{"type": "list", "items": [["a", {"type": "list", "items": ["a1"]}], ["b", {"type": "enum", "items": ["b1", "b2"]}]]}]"#,
    );
    let doc = p.document();
    let ps = doc.descendants("w:p");
    let a1 = num_of(ps[1]).unwrap();
    let b1 = num_of(ps[3]).unwrap();
    assert_eq!(a1.1, "1");
    assert_eq!(b1.1, "1");
    assert_ne!(a1.0, b1.0);
    assert_eq!(num_of(ps[4]).unwrap(), b1);
}

#[test]
fn ten_levels_deep_starts_a_new_list() {
    let mut json = String::from("\"x\"");
    for _ in 0..11 {
        json = format!("{{\"type\": \"list\", \"items\": [[\"i\", {json}]]}}");
    }
    let p = render_content(&format!("[{json}]"));
    let doc = p.document();
    let levels: Vec<u32> = doc
        .descendants("w:p")
        .iter()
        .filter_map(|p| num_of(p))
        .map(|(_, l)| l.parse().unwrap())
        .collect();
    assert_eq!(levels, [0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 1]);
}

#[test]
fn table_grid_spans_and_widths() {
    let p = render_content(
        r##"[{"type": "table", "columns": ["2cm", "1fr", "25%"],
            "header": [["A", "B", "C"]],
            "rows": [
                [{"content": "wide", "colspan": 2}, "c"],
                [{"content": "tall", "rowspan": 2, "fill": "#ff0000", "valign": "middle", "align": "center"}, "x", "y"],
                ["only"],
                {"cells": ["h", "i", "j"], "height": "1cm", "breakable": false}
            ],
            "column_align": ["left", "left", "right"], "inset": "2pt", "align": "center"}]"##,
    );
    let doc = p.document();
    let tbl = doc.descendants("w:tbl")[0];
    let grid: Vec<i32> = tbl
        .child("w:tblGrid")
        .unwrap()
        .elements()
        .map(|c| c.attr("w:w").unwrap().parse().unwrap())
        .collect();
    // A4 with 25 mm margins leaves 9072 twips.
    assert_eq!(grid[0], 1134);
    assert_eq!(grid[2], 2268);
    assert_eq!(grid.iter().sum::<i32>(), 9072);
    let pr = tbl.child("w:tblPr").unwrap();
    assert_eq!(pr.child("w:tblW").unwrap().attr("w:w"), Some("9072"));
    assert_eq!(
        pr.child("w:tblLayout").unwrap().attr("w:type"),
        Some("fixed")
    );
    assert_eq!(val(pr, "w:jc"), Some("center"));
    assert_eq!(
        pr.child("w:tblCellMar")
            .unwrap()
            .child("w:left")
            .unwrap()
            .attr("w:w"),
        Some("40")
    );
    let rows: Vec<_> = tbl.elements().filter(|e| e.name == "w:tr").collect();
    assert_eq!(rows.len(), 5);
    assert!(
        rows[0]
            .child("w:trPr")
            .unwrap()
            .child("w:tblHeader")
            .is_some()
    );
    let cells = |r: usize| {
        rows[r]
            .elements()
            .filter(|e| e.name == "w:tc")
            .collect::<Vec<_>>()
    };
    assert_eq!(
        val(cells(1)[0].child("w:tcPr").unwrap(), "w:gridSpan"),
        Some("2")
    );
    assert_eq!(
        cells(1)[0]
            .child("w:tcPr")
            .unwrap()
            .child("w:tcW")
            .unwrap()
            .attr("w:w"),
        Some((grid[0] + grid[1]).to_string().as_str())
    );
    let tall = cells(2)[0].child("w:tcPr").unwrap();
    assert_eq!(val(tall, "w:vMerge"), Some("restart"));
    assert_eq!(tall.child("w:shd").unwrap().attr("w:fill"), Some("FF0000"));
    assert_eq!(val(tall, "w:vAlign"), Some("center"));
    // The row below continues the tall cell, takes "only" and is filled up.
    let below = cells(3);
    assert_eq!(below.len(), 3);
    assert!(
        below[0]
            .child("w:tcPr")
            .unwrap()
            .child("w:vMerge")
            .is_some()
    );
    assert_eq!(below[1].text(), "only");
    assert_eq!(below[2].text(), "");
    // Alignment of columns and cells.
    let jc = |tc: &Element| {
        tc.descendants("w:jc")
            .first()
            .and_then(|j| j.attr("w:val"))
            .map(str::to_owned)
    };
    assert_eq!(jc(cells(1)[1]), Some("right".into()));
    assert_eq!(jc(cells(2)[0]), Some("center".into()));
    // Row properties.
    let last = rows[4].child("w:trPr").unwrap();
    assert!(last.child("w:cantSplit").is_some());
    // One centimetre with the 2 points above and below the text, which Word
    // adds to what stands here.
    assert_eq!(last.child("w:trHeight").unwrap().attr("w:val"), Some("487"));
    // Header cells are bold.
    assert!(cells(0)[0].descendants("w:b").len() == 2);
}

#[test]
fn table_lines_fills_and_nesting() {
    let p = render_content(
        r##"[{"type": "table", "stroke": {"all": "1pt #000000", "outer": "2pt #ff0000", "columns": "none", "header": "1.5pt"},
            "fill": {"header": "#111111", "odd": "#222222", "even": "#333333"},
            "header": [["h"]], "rows": [["1"], ["2"], [{"content": [{"type": "table", "grid": true, "rows": [["in"]]}], "stroke": {"left": "3pt"}}]]},
           {"type": "table", "width": "auto", "rows": [["a", "b"]]}]"##,
    );
    let doc = p.document();
    let tables = doc.descendants("w:tbl");
    let b = tables[0]
        .child("w:tblPr")
        .unwrap()
        .child("w:tblBorders")
        .unwrap();
    assert_eq!(b.child("w:top").unwrap().attr("w:sz"), Some("16"));
    assert_eq!(b.child("w:top").unwrap().attr("w:color"), Some("FF0000"));
    assert_eq!(b.child("w:insideH").unwrap().attr("w:sz"), Some("8"));
    assert_eq!(b.child("w:insideV").unwrap().attr("w:val"), Some("nil"));
    let rows: Vec<_> = tables[0].elements().filter(|e| e.name == "w:tr").collect();
    let fill = |r: usize| {
        rows[r].descendants("w:shd")[0]
            .attr("w:fill")
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        (fill(0), fill(1), fill(2)),
        ("111111".into(), "222222".into(), "333333".into())
    );
    assert_eq!(
        rows[0].descendants("w:tcBorders")[0]
            .child("w:bottom")
            .unwrap()
            .attr("w:sz"),
        Some("12")
    );
    assert_eq!(
        rows[3].descendants("w:tcBorders")[0]
            .child("w:left")
            .unwrap()
            .attr("w:sz"),
        Some("24")
    );
    // The nested table is a grid: no lines, and the cell ends in a paragraph.
    let inner = tables[1];
    assert_eq!(
        inner
            .child("w:tblPr")
            .unwrap()
            .child("w:tblBorders")
            .unwrap()
            .child("w:top")
            .unwrap()
            .attr("w:val"),
        Some("nil")
    );
    // An automatic table is fitted by Word.
    let auto = tables[2].child("w:tblPr").unwrap();
    assert_eq!(auto.child("w:tblW").unwrap().attr("w:type"), Some("auto"));
    assert!(auto.child("w:tblLayout").is_none());
}

#[test]
fn page_setup_and_sections() {
    let p = render(
        r##"{"hieratic": 1,
        "page": {"paper": "a5", "landscape": true, "margin": {"x": "2cm", "y": "1cm"}, "gutter": "5mm", "two_sided": true,
                 "columns": 2, "column_gutter": "8mm", "column_rule": true,
                 "header": "H", "even_header": "E", "first_footer": "F",
                 "numbering": "i", "number_start": 5, "valign": "middle",
                 "line_numbers": {"every": 5, "restart": "section"},
                 "stroke": "1pt #0000ff"},
        "content": ["a",
            {"type": "section", "page": {"paper": "letter", "columns": 1, "start": "continuous", "header": [], "numbering": "1", "number_start": 1}, "content": ["b", {"type": "table", "rows": [["t"]]}]},
            "c"]}"##,
    );
    let doc = p.document();
    let sections = doc.descendants("w:sectPr");
    assert_eq!(sections.len(), 3);
    let first = sections[0];
    let size = first.child("w:pgSz").unwrap();
    assert_eq!(
        (size.attr("w:w"), size.attr("w:h"), size.attr("w:orient")),
        (Some("11906"), Some("8391"), Some("landscape"))
    );
    let mar = first.child("w:pgMar").unwrap();
    assert_eq!(
        (mar.attr("w:left"), mar.attr("w:top"), mar.attr("w:gutter")),
        (Some("1134"), Some("567"), Some("283"))
    );
    let cols = first.child("w:cols").unwrap();
    assert_eq!(
        (cols.attr("w:num"), cols.attr("w:space"), cols.attr("w:sep")),
        (Some("2"), Some("454"), Some("1"))
    );
    let num = first.child("w:pgNumType").unwrap();
    assert_eq!(
        (num.attr("w:fmt"), num.attr("w:start")),
        (Some("lowerRoman"), Some("5"))
    );
    assert_eq!(val(first, "w:vAlign"), Some("center"));
    assert!(first.child("w:titlePg").is_some());
    assert_eq!(
        first.child("w:lnNumType").unwrap().attr("w:countBy"),
        Some("5")
    );
    assert_eq!(
        first
            .child("w:pgBorders")
            .unwrap()
            .child("w:top")
            .unwrap()
            .attr("w:color"),
        Some("0000FF")
    );
    let kinds: Vec<_> = first
        .elements()
        .filter(|e| e.name.ends_with("Reference"))
        .map(|e| format!("{}:{}", e.name, e.attr("w:type").unwrap()))
        .collect();
    // A page numbering without a footer brings a footer with the number.
    assert_eq!(
        kinds,
        [
            "w:headerReference:default",
            // A first page of its own keeps the usual header for the side
            // that is not given.
            "w:headerReference:first",
            "w:headerReference:even",
            "w:footerReference:default",
            "w:footerReference:first",
            // Even pages are switched on for the whole document, so the
            // side that was not given repeats the usual footer.
            "w:footerReference:even"
        ]
    );
    // The section in the middle: its own paper, on the same page, and it
    // ends in a paragraph of its own because its last block is a table.
    let second = sections[1];
    assert_eq!(val(second, "w:type"), Some("continuous"));
    // The paper changes; lying on its side is taken from the document.
    assert_eq!(second.child("w:pgSz").unwrap().attr("w:w"), Some("15840"));
    assert_eq!(second.child("w:pgSz").unwrap().attr("w:h"), Some("12240"));
    assert!(
        second.child("w:titlePg").is_none(),
        "a first page belongs to the document"
    );
    assert_eq!(
        second.child("w:pgNumType").unwrap().attr("w:start"),
        Some("1")
    );
    // The last part falls back to the page setup of the document.
    assert_eq!(
        sections[2].child("w:pgSz").unwrap().attr("w:w"),
        Some("11906")
    );
    assert!(
        sections[2]
            .child("w:pgNumType")
            .unwrap()
            .attr("w:start")
            .is_none()
    );
    let settings = p.xml("word/settings.xml");
    assert!(settings.child("w:mirrorMargins").is_some());
    assert!(settings.child("w:evenAndOddHeaders").is_some());
    // Page number fields in the footer.
    let footer = String::from_utf8(p.parts["word/footer1.xml"].clone()).unwrap();
    assert!(footer.contains("> PAGE </w:instrText>"));
}

#[test]
fn links_and_labels() {
    let p = render_content(
        r##"[{"type": "paragraph", "label": "my-label.1", "text": "target"},
            {"type": "paragraph", "label": "my_label_1", "text": "other"},
            [{"type": "link", "to": "#my-label.1", "text": "in", "tooltip": "tip"}, {"type": "link", "to": "https://example.com/a?b=1&c=2"}]]"##,
    );
    let doc = p.document();
    let marks: Vec<_> = doc
        .descendants("w:bookmarkStart")
        .iter()
        .map(|b| b.attr("w:name").unwrap().to_owned())
        .collect();
    assert_eq!(marks.len(), 2);
    assert_ne!(
        marks[0], marks[1],
        "labels that would give the same bookmark are told apart"
    );
    let links = doc.descendants("w:hyperlink");
    assert_eq!(links[0].attr("w:anchor"), Some(marks[0].as_str()));
    assert_eq!(links[0].attr("w:tooltip"), Some("tip"));
    assert_eq!(links[1].text(), "https://example.com/a?b=1&c=2");
    assert_eq!(
        val(links[1].descendants("w:rPr")[0], "w:rStyle"),
        Some("Hyperlink")
    );
}

#[test]
fn lists_take_text_properties_and_a_space_between_entries() {
    let p = render_content(
        r##"[{"type": "list", "size": 9, "color": "#ff0000", "spacing": "6pt",
             "items": ["a", ["b", {"type": "enum", "items": ["c"]}]]}]"##,
    );
    p.assert_sound();
    let doc = p.document();
    let ps = doc.descendants("w:p");
    assert_eq!(ps.len(), 3);
    for par in ps {
        // The look reaches the entries of the list inside as well.
        let r = par.descendants("w:rPr")[0];
        assert_eq!(val(r, "w:sz"), Some("18"));
        assert_eq!(val(r, "w:color"), Some("FF0000"));
        let ppr = par.child("w:pPr").unwrap();
        assert_eq!(ppr.child("w:spacing").unwrap().attr("w:after"), Some("120"));
        assert_eq!(val(ppr, "w:contextualSpacing"), Some("0"));
    }
}

#[test]
fn a_table_keeps_its_distance() {
    let p = render_content(
        r##"["before", {"type": "table", "above": "10pt", "below": "20pt", "rows": [["x"]]}, "after",
            {"type": "table", "rows": [["y"]]}, "end"]"##,
    );
    p.assert_sound();
    let doc = p.document();
    let body = doc.child("w:body").unwrap();
    let kinds: Vec<&str> = body.elements().map(|e| e.name.as_str()).collect();
    assert_eq!(
        kinds,
        ["w:p", "w:p", "w:tbl", "w:p", "w:tbl", "w:p", "w:sectPr"]
    );
    let ps: Vec<_> = body.elements().filter(|e| e.name == "w:p").collect();
    // The space above is a paragraph of that height.
    let spacer = ps[1].child("w:pPr").unwrap().child("w:spacing").unwrap();
    assert_eq!(
        (spacer.attr("w:line"), spacer.attr("w:lineRule")),
        (Some("200"), Some("exact"))
    );
    // The space below is carried by the paragraph that follows.
    let after = |i: usize| {
        ps[i]
            .child("w:pPr")
            .unwrap()
            .child("w:spacing")
            .unwrap()
            .attr("w:before")
    };
    assert_eq!(after(2), Some("400"));
    assert_eq!(after(3), Some("160"));
}

/// Word joins two tables that touch. A list may end in one, and a quotation
/// may start with one.
#[test]
fn tables_in_lists_and_quotations_stay_apart() {
    // The package checks that no two tables stand in a row.
    render_content(
        r#"[{"type": "list", "items": [["a", {"type": "table", "rows": [["1"]]}]]},
            {"type": "table", "rows": [["2"]]},
            {"type": "quote", "content": [{"type": "table", "rows": [["3"]]}]},
            {"type": "enum", "items": [["a", {"type": "table", "rows": [["4"]]}]]},
            {"type": "quote", "content": [{"type": "table", "rows": [["5"]]}]}]"#,
    );
}

#[test]
fn columns_of_a_page_can_have_widths_of_their_own() {
    let p = common::render(
        r#"{"hieratic": 1, "page": {"columns": ["5cm", "2fr", "1fr"], "column_gutter": "0.5cm"}, "content": ["a"]}"#,
    );
    let document = p.document();
    let cols = document.descendants("w:col");
    let width = |i: usize| cols[i].attr("w:w").unwrap().parse::<i32>().unwrap();
    assert_eq!(cols.len(), 3);
    assert_eq!(width(0), 2835);
    assert!((width(1) - 2 * width(2)).abs() <= 2);
    for (columns, said) in [
        (r#"["20cm", "1cm"]"#, "narrower"),
        (r#"["20cm", "3cm"]"#, "wider than the text"),
        ("[]", "1 to 45"),
        (r#"["x"]"#, ""),
    ] {
        let json =
            format!(r#"{{"hieratic": 1, "page": {{"columns": {columns}}}, "content": ["a"]}}"#);
        let error = hieratic::render(json.as_bytes(), &hieratic::Options::default()).unwrap_err();
        assert!(error.to_string().contains(said), "{error}");
    }
}
