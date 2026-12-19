//! Text, styles and paragraphs: each feature is looked up in the file.

mod common;

use common::{render, render_content};
use hieratic::xml::Element;

fn first<'a>(e: &'a Element, name: &str) -> &'a Element {
    e.descendants(name)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("no {name}"))
}

fn val<'a>(e: &'a Element, name: &str) -> Option<&'a str> {
    e.child(name).and_then(|c| c.attr("w:val"))
}

#[test]
fn a_string_is_a_paragraph_and_an_array_is_runs() {
    let p = render_content(r#"["One", ["Two ", {"type": "strong", "text": "bold"}], 3]"#);
    assert_eq!(p.paragraphs(), ["One", "Two bold", "3"]);
}

#[test]
fn character_formatting() {
    let p = render_content(
        r##"[[
        {"type": "span", "text": "a", "font": "Arial", "size": "14pt", "weight": "bold", "italic": true,
         "color": "#ff0000", "underline": "double", "strike": true, "highlight": "yellow",
         "smallcaps": true, "tracking": "1pt", "baseline_shift": "2pt", "lang": "de-DE", "hidden": true},
        {"type": "span", "text": "b", "case": "upper", "double_strike": true, "highlight": "#aabbcc", "color": "accent2"},
        {"type": "super", "text": "c"}, {"type": "sub", "text": "d"}, {"type": "emph", "text": "e"},
        {"type": "underline", "text": "f"}, {"type": "strike", "text": "g"}, {"type": "highlight", "text": "h"},
        {"type": "smallcaps", "text": "i"}, {"type": "upper", "text": "j"}, {"type": "code", "text": "k"},
        {"type": "span", "text": "l", "bold": false, "underline": false, "highlight": false}
    ]]"##,
    );
    let doc = p.document();
    let runs = doc.descendants("w:r");
    let rpr = |i: usize| runs[i].child("w:rPr").unwrap();
    let a = rpr(0);
    assert_eq!(a.child("w:rFonts").unwrap().attr("w:ascii"), Some("Arial"));
    assert_eq!(a.child("w:rFonts").unwrap().attr("w:cs"), Some("Arial"));
    assert_eq!(val(a, "w:sz"), Some("28"));
    assert!(a.child("w:b").is_some() && a.child("w:i").is_some());
    assert_eq!(val(a, "w:color"), Some("FF0000"));
    assert_eq!(val(a, "w:u"), Some("double"));
    assert!(a.child("w:strike").is_some() && a.child("w:smallCaps").is_some());
    assert_eq!(val(a, "w:highlight"), Some("yellow"));
    assert_eq!(val(a, "w:spacing"), Some("20"));
    assert_eq!(val(a, "w:position"), Some("4"));
    assert_eq!(val(a, "w:lang"), Some("de-DE"));
    assert!(a.child("w:vanish").is_some());
    let b = rpr(1);
    assert!(b.child("w:caps").is_some() && b.child("w:dstrike").is_some());
    assert_eq!(b.child("w:shd").unwrap().attr("w:fill"), Some("AABBCC"));
    assert_eq!(
        b.child("w:color").unwrap().attr("w:themeColor"),
        Some("accent2")
    );
    assert_eq!(val(rpr(2), "w:vertAlign"), Some("superscript"));
    assert_eq!(val(rpr(3), "w:vertAlign"), Some("subscript"));
    assert!(rpr(4).child("w:i").is_some());
    assert_eq!(val(rpr(5), "w:u"), Some("single"));
    assert!(rpr(6).child("w:strike").is_some());
    assert_eq!(val(rpr(7), "w:highlight"), Some("yellow"));
    assert!(rpr(8).child("w:smallCaps").is_some());
    assert!(rpr(9).child("w:caps").is_some());
    assert_eq!(val(rpr(10), "w:rStyle"), Some("CodeChar"));
    let l = rpr(11);
    assert_eq!(val(l, "w:b"), Some("0"));
    assert_eq!(val(l, "w:u"), Some("none"));
    assert_eq!(val(l, "w:highlight"), Some("none"));
}

#[test]
fn spans_nest_and_inner_settings_win() {
    let p = render_content(
        r#"[[{"type": "strong", "text": ["a", {"type": "emph", "text": "b"}, {"type": "span", "bold": false, "text": "c"}]}]]"#,
    );
    let doc = p.document();
    let runs = doc.descendants("w:r");
    assert!(runs[0].child("w:rPr").unwrap().child("w:i").is_none());
    let b = runs[1].child("w:rPr").unwrap();
    assert!(b.child("w:b").is_some() && b.child("w:i").is_some());
    assert_eq!(val(runs[2].child("w:rPr").unwrap(), "w:b"), Some("0"));
}

#[test]
fn line_breaks_tabs_and_forbidden_characters() {
    let p = render_content(
        r#"["a\nb\tc\u0001d", ["x", {"type": "linebreak"}, "y", {"type": "tab"}, "z"]]"#,
    );
    let doc = p.document();
    let ps = doc.descendants("w:p");
    assert_eq!(ps[0].descendants("w:br").len(), 1);
    assert_eq!(ps[0].descendants("w:tab").len(), 1);
    assert_eq!(
        p.paragraphs()[0],
        "abcd",
        "the control character is dropped"
    );
    assert_eq!(ps[1].descendants("w:br").len(), 1);
    assert_eq!(ps[1].descendants("w:tab").len(), 1);
}

#[test]
fn paragraph_formatting() {
    let p = render_content(
        r##"[{"type": "paragraph", "text": "x", "align": "justify", "indent": "1cm", "indent_end": "5mm",
            "first_line_indent": "12pt", "above": "6pt", "below": "12pt", "line_spacing": 1.5,
            "sticky": true, "breakable": false, "widow_control": false, "page_break_before": true,
            "tabs": [{"at": "8cm", "align": "right", "leader": "dots"}, {"at": "2cm"}],
            "stroke": {"left": "2pt #ff0000 dashed", "bottom": true}, "fill": "#eeeeee", "inset": "3pt",
            "hyphenate": false, "tight": true, "outline_level": 2, "bold": true},
           {"type": "paragraph", "text": "y", "hanging_indent": "1cm", "line_spacing": "14pt", "justify": true},
           {"type": "paragraph", "text": "z", "line_spacing": {"at_least": "16pt"}, "align": "center"}]"##,
    );
    let doc = p.document();
    let ps = doc.descendants("w:pPr");
    let a = ps[0];
    assert_eq!(val(a, "w:jc"), Some("both"));
    let ind = a.child("w:ind").unwrap();
    assert_eq!(ind.attr("w:left"), Some("567"));
    assert_eq!(ind.attr("w:right"), Some("283"));
    assert_eq!(ind.attr("w:firstLine"), Some("240"));
    let sp = a.child("w:spacing").unwrap();
    assert_eq!(
        (sp.attr("w:before"), sp.attr("w:after")),
        (Some("120"), Some("240"))
    );
    assert_eq!(
        (sp.attr("w:line"), sp.attr("w:lineRule")),
        (Some("360"), Some("auto"))
    );
    assert!(a.child("w:keepNext").is_some() && a.child("w:keepLines").is_some());
    assert_eq!(val(a, "w:widowControl"), Some("0"));
    assert!(a.child("w:pageBreakBefore").is_some());
    let tabs: Vec<_> = a.child("w:tabs").unwrap().elements().collect();
    assert_eq!(tabs[0].attr("w:pos"), Some("1134"), "tab stops are sorted");
    assert_eq!(
        (tabs[1].attr("w:val"), tabs[1].attr("w:leader")),
        (Some("right"), Some("dot"))
    );
    let bdr = a.child("w:pBdr").unwrap();
    let left = bdr.child("w:left").unwrap();
    assert_eq!(
        (left.attr("w:val"), left.attr("w:sz"), left.attr("w:color")),
        (Some("dashed"), Some("16"), Some("FF0000"))
    );
    assert_eq!(left.attr("w:space"), Some("3"));
    assert_eq!(bdr.child("w:bottom").unwrap().attr("w:val"), Some("single"));
    assert_eq!(a.child("w:shd").unwrap().attr("w:fill"), Some("EEEEEE"));
    assert!(a.child("w:suppressAutoHyphens").is_some());
    assert!(a.child("w:contextualSpacing").is_some());
    assert_eq!(val(a, "w:outlineLvl"), Some("1"));
    assert!(
        a.child("w:rPr").unwrap().child("w:b").is_some(),
        "the paragraph mark is bold too"
    );
    let b = ps[1];
    assert_eq!(b.child("w:ind").unwrap().attr("w:hanging"), Some("567"));
    assert_eq!(
        b.child("w:spacing").unwrap().attr("w:lineRule"),
        Some("exact")
    );
    assert_eq!(val(b, "w:jc"), Some("both"));
    assert_eq!(
        ps[2].child("w:spacing").unwrap().attr("w:lineRule"),
        Some("atLeast")
    );
    assert_eq!(val(ps[2], "w:jc"), Some("center"));
}

#[test]
fn right_to_left_text() {
    let p = render_content(
        r#"[{"type": "paragraph", "dir": "rtl", "lang": "ar-SA", "align": "left", "text": "مرحبا"}]"#,
    );
    let doc = p.document();
    let ppr = first(&doc, "w:pPr");
    assert!(ppr.child("w:bidi").is_some());
    // In a right-to-left paragraph Word's "left" is the right-hand side.
    assert_eq!(val(ppr, "w:jc"), Some("right"));
    let rpr = first(first(&doc, "w:r"), "w:rPr");
    assert!(rpr.child("w:rtl").is_some());
    assert_eq!(rpr.child("w:lang").unwrap().attr("w:bidi"), Some("ar-SA"));
}

#[test]
fn styles_become_word_styles() {
    let p = render(
        r##"{"hieratic": 1, "font": "Georgia", "size": 12, "lang": "de-DE", "justify": true,
        "theme": {"heading_font": "Arial", "body_font": "Georgia", "accent1": "#112233"},
        "styles": {
            "heading": {"color": "#000000"},
            "heading2": {"italic": true},
            "normal": {"below": "10pt"},
            "Fine Print": {"size": 8, "extends": "normal", "next": "normal"},
            "Shout": {"kind": "character", "bold": true, "case": "upper"},
            "Deep": {"extends": "Fine Print", "color": "#888888"}
        },
        "content": [
            {"type": "heading", "level": 2, "text": "H"},
            {"type": "paragraph", "style": "Fine Print", "text": ["x", {"type": "span", "style": "Shout", "text": "y"}]},
            {"type": "paragraph", "style": "Deep", "text": "z"},
            {"type": "paragraph", "style": "title", "text": "t"}
        ]}"##,
    );
    let styles = p.xml("word/styles.xml");
    let style = |id: &str| {
        styles
            .elements()
            .find(|s| s.attr("w:styleId") == Some(id))
            .unwrap_or_else(|| panic!("no style {id}"))
    };
    let named = |name: &str| {
        styles
            .elements()
            .find(|s| val(s, "w:name") == Some(name))
            .unwrap_or_else(|| panic!("no style named {name}"))
    };
    // Document-level properties land in Normal.
    let normal = style("Normal");
    assert_eq!(
        normal
            .child("w:rPr")
            .unwrap()
            .child("w:rFonts")
            .unwrap()
            .attr("w:ascii"),
        Some("Georgia")
    );
    assert_eq!(val(normal.child("w:rPr").unwrap(), "w:sz"), Some("24"));
    assert_eq!(val(normal.child("w:pPr").unwrap(), "w:jc"), Some("both"));
    // Its spacing lands in the defaults, where table styles can change it.
    let defaults = styles.child("w:docDefaults").unwrap();
    assert_eq!(first(defaults, "w:spacing").attr("w:after"), Some("200"));
    // "heading" changes every level, "heading2" only its own.
    let h1 = style("Heading1").child("w:rPr").unwrap();
    assert_eq!(val(h1, "w:color"), Some("000000"));
    assert!(h1.child("w:i").is_none());
    let h2 = style("Heading2").child("w:rPr").unwrap();
    assert_eq!(val(h2, "w:color"), Some("000000"));
    assert!(h2.child("w:i").is_some());
    assert_eq!(
        val(style("Heading2").child("w:pPr").unwrap(), "w:outlineLvl"),
        Some("1")
    );
    // Own styles keep their names and their inheritance.
    let fine = named("Fine Print");
    assert_eq!(fine.attr("w:customStyle"), Some("1"));
    assert_eq!(val(fine, "w:basedOn"), Some("Normal"));
    let deep = named("Deep");
    assert_eq!(val(deep, "w:basedOn"), fine.attr("w:styleId"));
    let shout = named("Shout");
    assert_eq!(shout.attr("w:type"), Some("character"));
    // The elements refer to the styles.
    let doc = p.document();
    let ps = doc.descendants("w:p");
    assert_eq!(
        val(ps[0].child("w:pPr").unwrap(), "w:pStyle"),
        Some("Heading2")
    );
    assert_eq!(
        val(ps[1].child("w:pPr").unwrap(), "w:pStyle"),
        fine.attr("w:styleId")
    );
    assert_eq!(
        val(first(ps[1], "w:rPr"), "w:rStyle"),
        shout.attr("w:styleId")
    );
    assert_eq!(
        val(ps[3].child("w:pPr").unwrap(), "w:pStyle"),
        Some("Title")
    );
    // The language of the document.
    let lang = first(styles.child("w:docDefaults").unwrap(), "w:lang");
    assert_eq!(lang.attr("w:val"), Some("de-DE"));
    // The theme.
    let theme = String::from_utf8(p.parts["word/theme/theme1.xml"].clone()).unwrap();
    assert!(theme.contains("<a:latin typeface=\"Arial\"/>") && theme.contains("112233"));
}

#[test]
fn headings_numbering_and_contents() {
    let p = render(
        r##"{"hieratic": 1, "styles": {"heading": {"numbering": "1.a"}}, "content": [
            {"type": "toc", "title": "Contents"},
            {"type": "heading", "text": "One", "label": "one"},
            {"type": "heading", "level": 2, "text": "Sub"},
            {"type": "heading", "text": "Foreword", "numbered": false},
            {"type": "heading", "text": "Hidden", "outlined": false},
            {"type": "heading", "text": "Two"},
            [{"type": "link", "to": "#one", "text": "see one"}]
        ]}"##,
    );
    let paragraphs = p.paragraphs();
    // The entries are filled in, numbered as Word will number them.
    assert_eq!(
        &paragraphs[..5],
        ["Contents", "1 One", "1.a Sub", "Foreword", "2 Two"]
    );
    let doc = p.document();
    // An unnumbered heading switches the numbering off; one that is left
    // out of the contents uses a style of its own.
    let headings: Vec<_> = doc
        .descendants("w:p")
        .into_iter()
        .filter(|p| {
            p.child("w:pPr")
                .and_then(|x| val(x, "w:pStyle"))
                .is_some_and(|s| s.starts_with("Heading"))
        })
        .collect();
    assert_eq!(headings.len(), 5);
    let num = headings[2]
        .child("w:pPr")
        .unwrap()
        .child("w:numPr")
        .unwrap();
    assert_eq!(val(num, "w:numId"), Some("0"));
    assert_eq!(
        val(headings[3].child("w:pPr").unwrap(), "w:pStyle"),
        Some("Heading1Unlisted")
    );
    // Both the contents and the label put a bookmark on the heading.
    let marks: Vec<_> = headings[0]
        .descendants("w:bookmarkStart")
        .iter()
        .map(|b| b.attr("w:name").unwrap().to_owned())
        .collect();
    assert_eq!(marks, ["_Toc000000001", "one"]);
    let numbering = String::from_utf8(p.parts["word/numbering.xml"].clone()).unwrap();
    assert!(numbering.contains("<w:pStyle w:val=\"Heading2\"/>"));
    assert!(numbering.contains("w:val=\"%1.%2\""));
}

#[test]
fn quote_code_divider_space_and_breaks() {
    let p = render_content(
        r#"[{"type": "quote", "content": ["a", "b"], "attribution": "c"},
            {"type": "code", "text": "x = 1\n  y = 2\n"},
            {"type": "divider"},
            {"type": "space", "amount": "2cm"},
            {"type": "pagebreak"},
            "after",
            {"type": "pagebreak"},
            {"type": "table", "rows": [["t"]]},
            {"type": "colbreak"},
            "col"]"#,
    );
    let doc = p.document();
    let ps = doc.descendants("w:p");
    let style = |i: usize| ps[i].child("w:pPr").and_then(|x| val(x, "w:pStyle"));
    assert_eq!(
        (style(0), style(1), style(2)),
        (Some("Quote"), Some("Quote"), Some("Quote"))
    );
    assert_eq!(p.paragraphs()[2], "\u{2014} c");
    assert_eq!(style(3), Some("Code"));
    assert_eq!(
        ps[3].descendants("w:br").len(),
        1,
        "the last line break of a code block is dropped"
    );
    assert_eq!(p.paragraphs()[3], "x = 1  y = 2");
    assert!(
        ps[4]
            .child("w:pPr")
            .unwrap()
            .child("w:pBdr")
            .unwrap()
            .child("w:bottom")
            .is_some()
    );
    assert_eq!(
        ps[5]
            .child("w:pPr")
            .unwrap()
            .child("w:spacing")
            .unwrap()
            .attr("w:line"),
        Some("1134")
    );
    // A page break before a paragraph is a property of that paragraph.
    assert!(
        ps[6]
            .child("w:pPr")
            .unwrap()
            .child("w:pageBreakBefore")
            .is_some()
    );
    // Before a table it needs a paragraph of its own.
    assert_eq!(ps[7].descendants("w:br")[0].attr("w:type"), Some("page"));
    let last = ps.last().unwrap();
    assert_eq!(last.descendants("w:br")[0].attr("w:type"), Some("column"));
}

#[test]
fn a_hanging_indent_moves_the_other_lines() {
    let p = render_content(
        r#"[{"type": "paragraph", "text": "x", "hanging_indent": "1cm"},
            {"type": "paragraph", "text": "y", "indent": "1cm", "hanging_indent": "1cm"}]"#,
    );
    let doc = p.document();
    let inds = doc.descendants("w:ind");
    // The first line stays at the indent, the others move inwards.
    assert_eq!(
        (inds[0].attr("w:left"), inds[0].attr("w:hanging")),
        (Some("567"), Some("567"))
    );
    assert_eq!(
        (inds[1].attr("w:left"), inds[1].attr("w:hanging")),
        (Some("1134"), Some("567"))
    );
}

#[test]
fn footnotes_and_endnotes_are_parts_of_their_own() {
    let p = render(
        r##"{"hieratic": 1,
        "footnotes": {"numbering": "*", "restart": "page", "position": "beneath_text"},
        "endnotes": {"numbering": "I", "start": 3, "position": "section_end"},
        "content": [
            ["a", {"type": "footnote", "text": ["see ", {"type": "link", "to": "https://example.org/", "text": "there"}]},
             "b", {"type": "endnote", "content": [{"type": "table", "rows": [["t"]]}]},
             "c", {"type": "footnote", "content": ["one", "two"]}]
        ]}"##,
    );
    p.assert_sound();
    let doc = p.document();
    let refs = doc.descendants("w:footnoteReference");
    assert_eq!(
        refs.iter().map(|r| r.attr("w:id")).collect::<Vec<_>>(),
        [Some("1"), Some("2")]
    );
    assert_eq!(doc.descendants("w:endnoteReference").len(), 1);

    let notes = p.xml("word/footnotes.xml");
    let items: Vec<_> = notes
        .elements()
        .filter(|e| e.name == "w:footnote")
        .collect();
    // Two separators, then the notes.
    assert_eq!(
        items.iter().map(|n| n.attr("w:id")).collect::<Vec<_>>(),
        [Some("-1"), Some("0"), Some("1"), Some("2")]
    );
    // Each note starts with its number, once.
    assert_eq!(items[2].descendants("w:footnoteRef").len(), 1);
    assert_eq!(items[3].descendants("w:footnoteRef").len(), 1);
    let pars: Vec<_> = items[3].elements().filter(|e| e.name == "w:p").collect();
    assert_eq!(pars.len(), 2);
    assert_eq!(
        val(pars[1].child("w:pPr").unwrap(), "w:pStyle"),
        Some("FootnoteText")
    );
    // The link of the note belongs to the part of the notes.
    let rels = String::from_utf8(p.parts["word/_rels/footnotes.xml.rels"].clone()).unwrap();
    assert!(rels.contains("https://example.org/"));

    // An endnote that starts with a table gets a paragraph for its number,
    // and ends with a paragraph as Word demands.
    let endnotes = p.xml("word/endnotes.xml");
    let note = endnotes
        .elements()
        .filter(|e| e.name == "w:endnote")
        .nth(2)
        .unwrap();
    let kinds: Vec<&str> = note.elements().map(|e| e.name.as_str()).collect();
    assert_eq!(kinds, ["w:p", "w:tbl", "w:p"]);

    // Word reads the numbering from the section.
    let sect = doc.descendants("w:sectPr")[0];
    let f = sect.child("w:footnotePr").unwrap();
    assert_eq!(val(f, "w:pos"), Some("beneathText"));
    assert_eq!(val(f, "w:numFmt"), Some("chicago"));
    assert_eq!(val(f, "w:numRestart"), Some("eachPage"));
    let e = sect.child("w:endnotePr").unwrap();
    assert_eq!(val(e, "w:pos"), Some("sectEnd"));
    assert_eq!(val(e, "w:numFmt"), Some("upperRoman"));
    assert_eq!(val(e, "w:numStart"), Some("3"));
    let settings = p.xml("word/settings.xml");
    assert_eq!(
        settings
            .child("w:footnotePr")
            .unwrap()
            .elements()
            .filter(|e| e.name == "w:footnote")
            .count(),
        2
    );
}

#[test]
fn a_document_without_notes_has_no_note_parts() {
    let p = render_content(r#"["a"]"#);
    assert!(!p.parts.contains_key("word/footnotes.xml"));
    assert!(!p.parts.contains_key("word/endnotes.xml"));
    assert!(p.xml("word/settings.xml").child("w:footnotePr").is_none());
}

fn field_codes(e: &hieratic::xml::Element) -> Vec<String> {
    e.descendants("w:instrText")
        .iter()
        .map(|i| i.text().trim().to_owned())
        .collect()
}

#[test]
fn fields_are_filled_in_by_word() {
    let p = render(
        r##"{"hieratic": 1, "info": {"title": "T", "author": ["A", "B"], "company": "C"},
        "page": {"header": [[{"type": "running_heading"}, {"type": "running-heading", "level": 2, "numbered": false}]]},
        "content": [[
            {"type": "field", "name": "date", "format": "d MMMM yyyy"},
            {"type": "field", "name": "time"},
            {"type": "field", "name": "title", "bold": true},
            {"type": "field", "name": "author"},
            {"type": "field", "name": "company"},
            {"type": "field", "name": "file-name"},
            {"type": "field", "name": "section_pages"}
        ]]}"##,
    );
    let doc = p.document();
    assert_eq!(
        field_codes(&doc),
        [
            "DATE \\@ \"d MMMM yyyy\"",
            "TIME",
            "TITLE",
            "AUTHOR",
            "DOCPROPERTY Company",
            "FILENAME",
            "SECTIONPAGES"
        ]
    );
    // What is known is shown until Word works the field out.
    let text = p.text();
    assert!(
        text.contains('T') && text.contains("A; B") && text.contains('C'),
        "{text}"
    );
    // A field begins and ends; one without a result has no separator.
    let chars: Vec<_> = doc
        .descendants("w:fldChar")
        .iter()
        .map(|c| c.attr("w:fldCharType").unwrap().to_owned())
        .collect();
    assert_eq!(chars.iter().filter(|c| *c == "begin").count(), 7);
    assert_eq!(chars.iter().filter(|c| *c == "end").count(), 7);
    assert_eq!(chars.iter().filter(|c| *c == "separate").count(), 4);
    // Headings are named by their level, in any language of Word.
    assert_eq!(
        field_codes(&p.xml("word/header1.xml")),
        ["STYLEREF 1", "STYLEREF 2"]
    );
}

#[test]
fn a_running_head_starts_with_the_first_heading() {
    let p = render(
        r##"{"hieratic": 1, "styles": {"heading": {"numbering": "1.1"}},
        "page": {"header": [[{"type": "running_heading"}]]},
        "content": [{"type": "heading", "level": 2, "text": "Below"}, {"type": "heading", "text": "First"}, {"type": "heading", "text": "Second"}]}"##,
    );
    let header = p.xml("word/header1.xml");
    assert_eq!(field_codes(&header), ["STYLEREF 1 \\n", "STYLEREF 1"]);
    assert_eq!(common::text_of(&header), "1 First");
}

#[test]
fn figures_references_and_their_lists() {
    let p = render(
        r##"{"hieratic": 1, "lang": "de-DE", "styles": {"heading": {"numbering": "1.1"}},
        "content": [
            {"type": "toc", "target": "figure", "title": "Abbildungen"},
            {"type": "toc", "target": "table"},
            {"type": "heading", "text": "Eins", "label": "h1"},
            {"type": "figure", "label": "f1", "caption": "Ein Bild", "content": "x"},
            {"type": "figure", "label": "t1", "caption": "Eine Tabelle", "content": {"type": "table", "rows": [["a"]]}},
            {"type": "figure", "kind": "listing", "caption": "Code", "content": {"type": "code", "text": "x"}},
            {"type": "figure", "caption": "Noch ein Bild", "content": "y"},
            {"type": "paragraph", "label": "p1", "text": "Ziel"},
            [{"type": "ref", "to": "h1"}, "|", {"type": "ref", "to": "h1", "form": "text"}, "|",
             {"type": "ref", "to": "f1"}, "|", {"type": "ref", "to": "#t1"}, "|",
             {"type": "ref", "to": "p1"}, "|", {"type": "ref", "to": "f1", "form": "page"}]
        ]}"##,
    );
    let doc = p.document();
    let body = doc.child("w:body").unwrap();
    // The words follow the language; each kind is counted on its own.
    let captions: Vec<String> = doc
        .descendants("w:p")
        .iter()
        .filter(|par| {
            par.child("w:pPr")
                .and_then(|p| p.child("w:pStyle"))
                .and_then(|s| s.attr("w:val"))
                == Some("Caption")
        })
        .map(|par| common::text_of(par))
        .collect();
    assert_eq!(
        captions,
        [
            "Abbildung 1: Ein Bild",
            "Tabelle 1: Eine Tabelle",
            "Listing 1: Code",
            "Abbildung 2: Noch ein Bild"
        ]
    );
    let codes = field_codes(&doc);
    assert!(
        codes.contains(&"TOC \\h \\z \\c \"Abbildung\"".to_owned()),
        "{codes:?}"
    );
    assert!(
        codes.contains(&"TOC \\h \\z \\c \"Tabelle\"".to_owned()),
        "{codes:?}"
    );
    assert!(
        codes.contains(&"SEQ Abbildung \\* ARABIC".to_owned()),
        "{codes:?}"
    );
    assert!(
        codes.contains(&"SEQ Listing \\* ARABIC".to_owned()),
        "{codes:?}"
    );
    // The caption of a table stands above it, that of a figure below.
    let kinds: Vec<&str> = body.elements().map(|e| e.name.as_str()).collect();
    let table = kinds.iter().position(|k| *k == "w:tbl").unwrap();
    let before = body.elements().nth(table - 1).unwrap();
    assert!(common::text_of(before).starts_with("Tabelle 1"));
    // References are fields; what they show at first is what Word will
    // show: the number, the text, the name of the figure.
    let refs: Vec<&String> = codes
        .iter()
        .filter(|c| c.starts_with("REF ") || (c.starts_with("PAGEREF ") && !c.contains("_Toc")))
        .collect();
    assert_eq!(
        refs,
        [
            "REF h1 \\n \\h",
            "REF h1 \\h",
            "REF f1 \\h",
            "REF t1 \\h",
            "PAGEREF p1 \\h",
            "PAGEREF f1 \\h"
        ]
    );
    let last = common::text_of(doc.descendants("w:p").last().unwrap());
    assert_eq!(last, "1|Eins|Abbildung 1|Tabelle 1||");
    // The lists show the captions.
    let text = p.text();
    assert!(text.contains("Abbildung 2: Noch ein Bild"));
}

#[test]
fn figures_are_numbered_as_asked() {
    let p = render(
        r##"{"hieratic": 1, "content": [
            {"type": "figure", "numbering": "I", "caption": "One", "content": "x", "label": "missing-not"},
            {"type": "figure", "numbering": "I", "caption": "Two", "content": "x"},
            {"type": "figure", "numbering": "none", "caption": "Bare", "content": "x"},
            {"type": "contents", "target": "figure"},
            [{"type": "reference", "to": "missing-not", "form": "normal"}]
        ]}"##,
    );
    let doc = p.document();
    assert_eq!(
        field_codes(&doc)[..2],
        ["SEQ Figure \\* ROMAN", "SEQ Figure \\* ROMAN"]
    );
    let paragraphs = p.paragraphs();
    assert!(
        paragraphs.iter().any(|t| t == "Figure II: Two"),
        "{paragraphs:?}"
    );
    assert!(paragraphs.iter().any(|t| t == "Bare"));
}
