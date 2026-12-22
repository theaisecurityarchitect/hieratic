//! Looks that go on from an element to what is in it, and the words of the
//! sibling for PDF.

mod common;

use common::{Package, problems, render, render_content};
use hieratic::Options;

fn made(content: &str) -> Package {
    let p = render_content(&format!("[{content}]"));
    p.assert_sound();
    p
}

fn xml(content: &str) -> String {
    made(content).raw("word/document.xml")
}

fn warnings(content: &str) -> Vec<String> {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    hieratic::examine(json.as_bytes(), &Options::default())
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[track_caller]
fn refused(content: &str, piece: &str, count: usize) {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let found = problems(&json);
    let n = found.iter().filter(|p| p.contains(piece)).count();
    assert_eq!(n, count, "{content}: {found:?}");
}

#[test]
fn looks_go_on_to_the_content() {
    for outer in [
        r#"{"type": "figure", "content": [CONTENT], LOOKS}"#,
        r#"{"type": "columns", "content": [CONTENT], LOOKS}"#,
        r#"{"type": "quote", "content": [CONTENT], LOOKS}"#,
        r#"{"type": "block", "content": [CONTENT], LOOKS}"#,
        r#"{"type": "pad", "content": [CONTENT], LOOKS}"#,
        r#"{"type": "stack", "items": [CONTENT], LOOKS}"#,
        r#"{"type": "list", "items": [CONTENT], LOOKS}"#,
        r#"{"type": "enum", "items": [CONTENT], LOOKS}"#,
        r#"{"type": "terms", "items": [{"term": "T", "description": [CONTENT]}], LOOKS}"#,
        r#"{"type": "table", "rows": [[CONTENT]], LOOKS}"#,
        r#"{"type": "table", "rows": [[{"content": [CONTENT], LOOKS}]]}"#,
        r#"{"type": "rect", "width": "5cm", "height": "5cm", "content": [CONTENT], LOOKS}"#,
    ] {
        let looks = r#""font": "Georgia", "italic": true, "justify": true"#;
        for content in [
            r#""Words""#,
            r#"["Words"]"#,
            r#"{"type": "paragraph", "text": "Words"}"#,
        ] {
            let json = outer.replace("CONTENT", content).replace("LOOKS", looks);
            let x = xml(&json);
            let at = x.find(">Words<").expect(&json);
            let par = &x[x[..at].rfind("<w:p>").unwrap_or(0)..at];
            assert!(par.contains("<w:jc w:val=\"both\"/>"), "{json}: {par}");
            assert!(par.contains("Georgia"), "{json}: {par}");
            assert!(par.contains("<w:i/>"), "{json}: {par}");
        }
    }
}

#[test]
fn what_is_nearer_goes_first() {
    let x = xml(
        r#"{"type": "figure", "font": "Georgia", "bold": true, "justify": true, "content": [{"type": "paragraph", "text": "Own", "font": "Arial", "weight": 400, "align": "center"}]}"#,
    );
    assert!(x.contains("Arial") && x.contains("w:val=\"center\""));
    assert!(!x.contains("\"both\""), "{x}");
    let x = xml(
        r#"{"type": "figure", "font": "Georgia", "content": [{"type": "stack", "font": "Arial", "items": ["Own"]}]}"#,
    );
    assert!(x.contains("Arial") && !x.contains("Georgia"), "{x}");
    // A heading keeps its size and weight.
    let x = xml(
        r#"{"type": "columns", "size": 8, "bold": false, "content": [{"type": "heading", "text": "Head"}, "x"]}"#,
    );
    assert_eq!(x.matches("<w:rPr><w:b w:val=\"0\"/>").count(), 2, "{x}");
}

#[test]
fn a_mistake_is_told_once() {
    refused(
        r#"{"type": "figure", "size": "much", "content": ["a", "b", "c"]}"#,
        "/content/0/size",
        1,
    );
    refused(
        r#"{"type": "block", "leading": true, "region": "Schweiz", "content": ["a", "b"]}"#,
        "/content/0/",
        2,
    );
    refused(
        r#"{"type": "figure", "colour": "red", "content": ["a"]}"#,
        "colour",
        1,
    );
    let w = warnings(
        r#"{"type": "figure", "highlight": {"fill": "yellow", "radius": "2pt"}, "content": ["a", "b"]}"#,
    );
    assert_eq!(w.len(), 1, "{w:?}");
}

#[test]
fn lines_paragraphs_and_places_in_other_words() {
    let x = xml(r#"{"type": "paragraph", "text": "a", "leading": "1.18em", "par_spacing": 7}"#);
    assert!(
        x.contains("w:line=\"360\"") && x.contains("w:after=\"140\""),
        "{x}"
    );
    let x = xml(r#"{"type": "paragraph", "text": "a", "lang": "de", "region": "ch"}"#);
    assert!(x.contains("de-CH"), "{x}");
    let p = render(
        r#"{"hieratic": 1, "lang": "de", "region": "AT", "leading": "1.18em", "styles": {"s": {"leading": "1.18em"}}, "content": ["a"]}"#,
    );
    let s = p.raw("word/styles.xml");
    assert!(
        s.contains("de-AT") && s.matches("w:line=\"360\"").count() >= 2,
        "{s}"
    );
}

#[test]
fn quotation_marks_follow_the_element() {
    let t = made(r#"{"type": "paragraph", "text": "a \"b\" c", "smart_quotes": true, "lang": "de", "region": "CH"}, "a \"b\" c""#).text();
    assert!(t.contains("a «b» c") && t.contains("a \"b\" c"), "{t}");
    let t = made(r#"{"type": "quote", "quotes": true, "lang": "de", "content": ["One", "Two"]}"#)
        .text();
    assert!(t.contains("„One") && t.contains("Two“"), "{t}");
    let t = made(r#"["x ", {"type": "quote", "quotes": false, "text": "bare"}]"#).text();
    assert!(t.contains("x bare"), "{t}");
}

#[test]
fn a_line_over_text_and_room_between_words() {
    let x = xml(r#"["a ", {"type": "overline", "text": "b, (c; d\\"}]"#);
    assert!(x.contains(" EQ \\x \\to("), "{x}");
    // What would part the field stands there as a sign of the same look.
    let code = x
        .split("\\to(")
        .nth(1)
        .unwrap()
        .split("</w:instrText>")
        .next()
        .unwrap();
    let code = &code[..code.len() - 2];
    assert!(!code.contains([',', ';', '(', ')', '\\']), "{code}");
    assert!(x.contains("b, (c; d\\"));
    let x = xml(r#"{"type": "paragraph", "text": "a b", "size": 10, "word_spacing": "300%"}"#);
    assert!(x.contains("<w:spacing w:val=\"100\"/>"), "{x}");
    refused(
        r#"{"type": "paragraph", "text": "a", "word_spacing": "x%"}"#,
        "width of a space",
        1,
    );
    let x = xml(r#"["A ", {"type": "lower", "text": "SMALL Ä"}]"#);
    assert!(x.contains("small ä"));
    // A style says it for all its paragraphs.
    let p = render(
        r#"{"hieratic": 1, "styles": {"a": {"case": "lower"}, "b": {"extends": "a", "overline": true}}, "content": [{"type": "paragraph", "style": "b", "text": "BIG"}]}"#,
    );
    p.assert_sound();
    let x = p.raw("word/document.xml");
    assert!(x.contains("big") && x.contains("\\x \\to"), "{x}");
}

#[test]
fn numbers_count_down() {
    let x = made(
        r#"{"type": "enum", "reversed": true, "items": ["c", {"number": 9, "content": "i"}, "h"]}"#,
    );
    let n = x.raw("word/numbering.xml");
    for start in [3, 9, 8] {
        assert!(
            n.contains(&format!("<w:startOverride w:val=\"{start}\"/>")),
            "{n}"
        );
    }
}

#[test]
fn rows_have_heights() {
    let x = xml(
        r#"{"type": "table", "row_heights": ["1cm", "auto", "2cm"], "header": [["h"]], "rows": [["a"], ["b"], ["c"], [{"content": "d", "breakable": false}]]}"#,
    );
    assert_eq!(x.matches("<w:trHeight w:val=\"1054\"").count(), 3, "{x}");
    assert_eq!(x.matches("<w:trHeight w:val=\"487\"").count(), 1);
    assert!(x.contains("<w:cantSplit/>"));
    let w =
        warnings(r#"{"type": "table", "repeat": "footer", "rows": [["a"]], "header": [["h"]]}"#);
    assert!(w[0].contains("repeats header rows only"), "{w:?}");
}

#[test]
fn weak_space_goes_away() {
    let heights = |content: &str| xml(content).matches("w:lineRule=\"exact\"").count();
    let weak = r#"{"type": "space", "amount": "1cm", "weak": true}"#;
    let strong = r#"{"type": "space", "amount": "5mm"}"#;
    assert_eq!(heights(&format!(r#"{weak}, "a", {weak}, "b", {weak}"#)), 1);
    assert_eq!(
        heights(&format!(r#""a", {weak}, {strong}, {weak}, "b""#)),
        1
    );
    assert_eq!(
        heights(&format!(r#""a", {{"type": "pagebreak"}}, {weak}, "b""#)),
        0
    );
    let p = render(
        r#"{"hieratic": 1, "page": {"columns": 2}, "content": [{"type": "colbreak", "weak": true}, "a", {"type": "colbreak"}, {"type": "colbreak", "weak": true}, "b"]}"#,
    );
    let x = p.raw("word/document.xml");
    assert_eq!(x.matches("w:type=\"column\"").count(), 1, "{x}");
}

#[test]
fn shapes_take_the_sizes_of_the_sibling() {
    let x = xml(r#"{"type": "circle", "width": 60, "fill": "teal"}"#);
    assert!(x.contains("cx=\"762000\" cy=\"762000\""), "{x}");
    let x = xml(r#"{"type": "ellipse", "radius": 30, "fill": "teal"}"#);
    assert!(x.contains("cx=\"762000\" cy=\"762000\""), "{x}");
    let x = xml(r#"{"type": "rect", "width": 50, "height": 50, "outset": 5, "fill": "teal"}"#);
    assert!(x.contains("cx=\"762000\" cy=\"762000\""), "{x}");
    refused(
        r#"{"type": "circle", "width": 10, "radius": 5}"#,
        "not both",
        1,
    );
}

#[test]
fn an_outline_that_crosses_itself_is_filled() {
    let star = |rule: &str| {
        xml(&format!(
            r#"{{"type": "polygon", "points": [[50,0],[79,90],[2,35],[98,35],[21,90]], "fill": "teal"{rule}}}"#
        ))
    };
    assert_eq!(star("").matches("<a:path ").count(), 2);
    assert_eq!(
        star(r#", "fill_rule": "even-odd""#)
            .matches("<a:path ")
            .count(),
        1
    );
}

#[test]
fn headers_show_three_kinds_of_headings() {
    let p = render(
        r#"{"hieratic": 1, "page": {"header": [[{"type": "running_heading", "pick": "last"}, {"type": "running_heading", "pick": "before"}]]}, "content": [{"type": "heading", "text": "One"}, "a", {"type": "pagebreak"}, {"type": "heading", "text": "Two"}]}"#,
    );
    p.assert_sound();
    let h = p.raw("word/header1.xml");
    assert!(
        h.contains("STYLEREF 1 \\l") && h.matches("STYLEREF").count() >= 2,
        "{h}"
    );
}

#[test]
fn pages_are_bound_at_the_right() {
    let p = render(
        r#"{"hieratic": 1, "page": {"binding": "right", "two_sided": true, "margin": {"left": "4cm", "right": "2cm", "top": "3cm", "bottom": "3cm"}, "header_ascent": "1cm", "foreground": [{"type": "circle", "radius": 9}]}, "content": ["a"]}"#,
    );
    p.assert_sound();
    let x = p.raw("word/document.xml");
    assert!(
        x.contains("<w:rtlGutter/>") && x.contains("w:left=\"1134\""),
        "{x}"
    );
    assert!(p.raw("word/header1.xml").contains("ellipse"));
}

/// A PDF file with one page: a red box.
fn pdf() -> Vec<u8> {
    pdf_with("1 0 0 rg 10 10 80 30 re f", "", &[])
}

/// A PDF file with one page, and more objects from the fifth on.
fn pdf_with(draws: &str, resources: &str, more: &[&str]) -> Vec<u8> {
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 50]/Contents 4 0 R/Resources<<{resources}>>>>"
        ),
        format!("<</Length {}>>stream\n{draws}\nendstream", draws.len()),
    ];
    objects.extend(more.iter().map(|&o| o.to_owned()));
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj{o}endobj\n", i + 1).bytes());
    }
    let start = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
    for a in &at {
        out.extend(format!("{a:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer<</Size {}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF",
            at.len() + 1
        )
        .bytes(),
    );
    out
}

#[cfg(feature = "pdf-pages")]
#[test]
fn a_page_of_a_pdf_file_is_a_picture() {
    let mut files = hieratic::Files::new();
    files.insert("a.pdf", pdf());
    let make = |page: u32, files: &hieratic::Files| {
        let json = format!(
            r#"{{"hieratic": 1, "content": [{{"type": "image", "src": "a.pdf", "page": {page}}}]}}"#
        );
        let options = Options {
            files: files.clone(),
            ..Options::default()
        };
        hieratic::render(json.as_bytes(), &options)
    };
    let p = Package::open(&make(1, &files).unwrap());
    p.assert_sound();
    let png = p.parts.iter().find(|(n, _)| n.ends_with(".png")).unwrap().1;
    // 100 by 50 points with 300 dots to the inch.
    let side = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    assert!((side(16)).abs_diff(417) <= 1 && side(20).abs_diff(208) <= 1);
    let x = p.raw("word/document.xml");
    let wide: i64 = x
        .split("<wp:extent cx=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!((wide - 1_270_000).abs() < 3000, "{wide}");
    assert!(
        make(2, &files)
            .unwrap_err()
            .to_string()
            .contains("no page 2")
    );
    assert!(make(0, &files).unwrap_err().to_string().contains("from 1"));
    // Damaged at every place: an error or a picture, and it ends.
    let whole = pdf();
    for cut in (0..whole.len()).step_by(41) {
        let mut torn = whole.clone();
        torn[cut] ^= 0x15;
        let mut files = hieratic::Files::new();
        files.insert("a.pdf", torn);
        let _ = make(1, &files);
        let mut files = hieratic::Files::new();
        files.insert("a.pdf", whole[..cut].to_vec());
        let _ = make(1, &files);
    }
}

/// Medu names a place in the sheet Hieratic makes for it, which nobody knows.
#[cfg(feature = "pdf-pages")]
#[test]
fn a_damaged_pdf_file_is_named_by_its_place_in_the_document() {
    let draws = "q 80 0 0 30 10 10 cm /I Do Q";
    let photo = |filter: &str, data: &str| {
        let image = format!(
            "<</Type/XObject/Subtype/Image/Width 9/Height 9/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter/{filter}/Length {}>>stream\n{data}\nendstream",
            data.len()
        );
        pdf_with(draws, "/XObject<</I 5 0 R>>", &[&image])
    };
    let mut all = vec![
        photo("DCTDecode", "no photo"),
        photo("JPXDecode", "no photo"),
        photo("FlateDecode", "no pixels"),
        b"%PDF-1.4\nnothing".to_vec(),
    ];
    let whole = pdf();
    all.extend((0..whole.len()).step_by(7).map(|cut| {
        let mut torn = whole.clone();
        torn[cut] ^= 0x15;
        torn
    }));
    let mut refused = 0;
    for file in all {
        let mut options = Options::default();
        options.files.insert("a.pdf", file);
        let json = br#"{"hieratic": 1, "content": ["a", "b", {"type": "image", "src": "a.pdf"}]}"#;
        if let Err(e) = hieratic::render(json, &options) {
            let e = e.to_string();
            assert!(e.contains("/content/2"), "{e}");
            assert!(!e.contains("/content/0") && !e.contains("page.pdf"), "{e}");
            println!("{e}");
            refused += 1;
        }
    }
    assert!(refused > 0);
}

#[test]
fn small_things_of_other_words() {
    // A line that was taken out and had a line over it.
    let x = xml(
        r#"{"type": "paragraph", "text": ["a ", {"type": "deleted", "text": [{"type": "overline", "text": "b"}]}]}"#,
    );
    assert!(
        x.contains("<w:delInstrText") && !x.contains("<w:instrText"),
        "{x}"
    );
    // Wide spaces stay under the line.
    let x = xml(r#"{"type": "paragraph", "overline": true, "word_spacing": 5, "text": "a b"}"#);
    assert!(x.contains("<w:spacing w:val=\"100\"/>"), "{x}");
    assert_eq!(x.matches("EQ ").count(), 1, "{x}");
    // Angles as text.
    let turn = xml(r#"{"type": "divider", "angle": "0.25turn", "length": 50}"#);
    assert_eq!(
        turn,
        xml(r#"{"type": "divider", "angle": 90, "length": 50}"#)
    );
    // Marks around a list alone.
    let x = xml(
        r#"{"type": "quote", "quotes": true, "lang": "en", "content": [{"type": "list", "items": ["a", "b"]}]}"#,
    );
    let (open, close) = (x.find('\u{201c}').unwrap(), x.find('\u{201d}').unwrap());
    assert!(
        open < x.find(">a<").unwrap() && x.find(">b<").unwrap() < close,
        "{x}"
    );
    refused(
        r#"{"type": "enum", "reversed": true, "start": 2, "items": ["a", "b", "c"]}"#,
        "cannot count down",
        1,
    );
    xml(
        r#"{"type": "enum", "reversed": true, "start": 2, "items": ["a", {"number": 9, "content": "b"}, "c"]}"#,
    );
    // Marks stand beside the last words, not beside a drawing.
    let x = xml(
        r#"{"type": "quote", "quotes": true, "content": ["mid", {"type": "rect", "width": 9, "height": 9}]}"#,
    );
    assert!(
        x.find('\u{201d}').unwrap() < x.find("<w:drawing>").unwrap(),
        "{x}"
    );
    // A shape that reaches further begins before its place.
    let x = xml(
        r#"{"type": "group", "elements": [{"type": "rect", "x": 20, "y": 20, "width": 10, "height": 10, "outset": 5}]}"#,
    );
    assert!(x.contains("<a:off x=\"190500\" y=\"190500\"/>"), "{x}");
    // One element in a line takes the looks of a paragraph there.
    let x = xml(
        r#"{"type": "block", "align": "right", "line_spacing": 2, "content": [{"type": "strong", "text": "x"}]}"#,
    );
    assert!(x.contains("w:line=\"480\""), "{x}");
}
