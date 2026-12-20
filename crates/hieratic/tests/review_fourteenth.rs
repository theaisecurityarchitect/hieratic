//! The findings of the fourteenth review: new content in cells and headers,
//! old form fields, other pictures, and what settling and tracking leave.

mod common;

use common::{Package, in_part};
use hieratic::picture::solid_png;
use hieratic::{Files, Options};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

const DOCUMENT: &str = "word/document.xml";
const ME: &str = r#""track_changes": {"author": "Me"}"#;

fn options(file: Option<&[u8]>) -> Options {
    let mut files = Files::new();
    files.insert("old.png", solid_png(40, 20, [200, 0, 0, 255]));
    files.insert("new.png", solid_png(20, 20, [0, 0, 200, 255]));
    files.insert("other.png", solid_png(30, 20, [0, 200, 0, 255]));
    files.insert("mark.svg", SVG.to_vec());
    if let Some(file) = file {
        files.insert("f.docx", file.to_vec());
    }
    Options {
        files,
        ..Options::default()
    }
}

const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 48"><rect width="96" height="48" fill="#06c"/></svg>"##;

fn made(json: &str) -> Vec<u8> {
    hieratic::render(json.as_bytes(), &options(None)).unwrap_or_else(|e| panic!("{e}"))
}

fn try_edit(file: &[u8], rest: &str) -> Result<Vec<u8>, String> {
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options(Some(file))).map_err(|e| e.to_string())
}

#[track_caller]
fn edit(file: &[u8], rest: &str) -> Vec<u8> {
    try_edit(file, rest).unwrap_or_else(|e| panic!("{e}"))
}

/// Makes changes that are shown as tracked.
#[track_caller]
fn tracked(file: &[u8], changes: &str) -> Vec<u8> {
    edit(file, &format!(r#"{ME}, "changes": [{changes}]"#))
}

#[track_caller]
fn settled(file: &[u8], how: &str) -> Vec<u8> {
    edit(file, &format!(r#""changes": [{{{how}}}]"#))
}

/// A file with this text, written as Word stores it.
fn with_body(body: &str) -> Vec<u8> {
    let file = made(r#"{"hieratic": 1, "content": ["x"]}"#);
    in_part(&file, DOCUMENT, |text| {
        let start = text.find("<w:body>").unwrap() + "<w:body>".len();
        let end = text.rfind("<w:sectPr").unwrap();
        format!("{}{body}{}", &text[..start], &text[end..])
    })
}

fn part(file: &[u8], name: &str) -> String {
    let p = Package::open(file);
    let data = p.parts.get(name).unwrap_or_else(|| panic!("no {name}"));
    String::from_utf8(data.clone()).unwrap()
}

/// What stands in the text, without the last section.
fn body(file: &[u8]) -> String {
    let text = part(file, DOCUMENT);
    let start = text.find("<w:body>").unwrap() + "<w:body>".len();
    let end = text.rfind("<w:sectPr").unwrap();
    text[start..end].replace(" xml:space=\"preserve\"", "")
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

/// A control in a line.
fn control(tag: &str, inner: &str) -> String {
    format!(
        r#"<w:sdt><w:sdtPr><w:tag w:val="{tag}"/><w:text/></w:sdtPr><w:sdtContent>{inner}</w:sdtContent></w:sdt>"#
    )
}

/// An old form field with a text; `end` is what stands at its end.
fn form(name: &str, shown: &str, end: &str) -> String {
    format!(
        r#"<w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="{name}"/><w:enabled/><w:textInput/></w:ffData></w:fldChar></w:r>{}{shown}{end}"#,
        code(" FORMTEXT ")
    )
}

/// The drawing of a picture with this alternative text, and the file it
/// belongs to.
fn pictured(alt: &str) -> (Vec<u8>, String) {
    let file =
        made(r#"{"hieratic": 1, "content": [{"type": "image", "src": "old.png", "alt": "ALT"}]}"#);
    let text = part(&file, DOCUMENT);
    let start = text.find("<w:drawing>").unwrap();
    let end = text.find("</w:drawing>").unwrap() + "</w:drawing>".len();
    (file, text[start..end].replace("ALT", alt))
}

fn with_text(file: &[u8], body: &str) -> Vec<u8> {
    in_part(file, DOCUMENT, |text| {
        let start = text.find("<w:body>").unwrap() + "<w:body>".len();
        let end = text.rfind("<w:sectPr").unwrap();
        format!("{}{body}{}", &text[..start], &text[end..])
    })
}

fn media(file: &[u8]) -> Vec<Vec<u8>> {
    let p = Package::open(file);
    let all = p.parts.iter().filter(|(n, _)| n.contains("media/"));
    all.map(|(_, d)| d.clone()).collect()
}

fn inspected(file: &[u8]) -> serde_json::Value {
    hieratic::inspect(file, &options(None).limits).expect("a list")
}

/// The numbers of all changes, each of which is there once.
#[track_caller]
fn unique_changes(text: &str) {
    let mut seen = std::collections::BTreeSet::new();
    for name in ["<w:ins ", "<w:del ", "<w:bookmarkStart "] {
        for piece in text.split(name).skip(1) {
            let id = piece.split("w:id=\"").nth(1).unwrap();
            let id = id.split('"').next().unwrap();
            assert!(seen.insert(id.to_owned()), "{id} twice in {text}");
        }
    }
}

/// A picture in a text box stands there twice: for Word and for older
/// programs.
fn boxed(drawing: &str) -> String {
    let inner = format!("<w:txbxContent><w:p><w:r>{drawing}</w:r></w:p></w:txbxContent>");
    format!(
        r#"<w:p><w:r><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="wps"><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="900000" cy="900000"/><wp:docPr id="900" name="Box"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:txbx>{inner}</wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" style="width:70pt;height:70pt"><v:textbox>{inner}</v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#
    )
}

/// 1.
#[test]
fn a_picture_placeholder_in_a_text_box_is_filled_in_both_copies() {
    let (file, drawing) = pictured("{{ p | picture }}Photo");
    let file = with_text(&file, &(boxed(&drawing) + &p("end")));
    let out = edit(
        &file,
        r#""data": {"p": "new.png"}, "changes": [{"fill": true}]"#,
    );
    let text = part(&out, DOCUMENT);
    assert!(!text.contains('\u{1}') && !text.contains("{{"), "{text}");
    assert_eq!(text.matches("descr=\"Photo\"").count(), 2);
    assert_eq!(media(&out), [solid_png(20, 20, [0, 0, 200, 255])]);

    // Deleted text stays as it is.
    let (file, drawing) = pictured("{{ p | picture }}Photo");
    let file = with_text(
        &file,
        &format!(
            r#"<w:p><w:del w:id="5" w:author="Bob"><w:r>{drawing}</w:r></w:del></w:p>{}"#,
            p("{{ t }}")
        ),
    );
    let out = edit(
        &file,
        r#""data": {"p": "new.png", "t": "T"}, "changes": [{"fill": true}]"#,
    );
    let text = part(&out, DOCUMENT);
    assert!(
        !text.contains('\u{1}') && text.contains("{{ p | picture }}Photo"),
        "{text}"
    );
    assert_eq!(media(&out), [solid_png(40, 20, [200, 0, 0, 255])]);
}

/// 2.
#[test]
fn a_control_in_a_line_stays_when_its_text_goes() {
    let file = with_body(&format!(
        "<w:p>{}{}{}</w:p>{}",
        run("N: "),
        control("a", ""),
        control("b", &run("Max")),
        p("e")
    ));
    for changes in [
        r#"{"control": "b", "text": ""}"#,
        r#"{"control": "a", "text": "Ann"}"#,
        r#"{"replace": {"Max": ""}}"#,
    ] {
        let t = tracked(&file, changes);
        for how in [r#""accept": true"#, r#""reject": true"#] {
            let out = body(&settled(&t, how));
            assert_eq!(out.matches("<w:tag ").count(), 2, "{changes} {how}: {out}");
        }
    }
    // With its paragraph it goes, and comes back.
    let t = tracked(&file, r#"{"block": 1, "remove": true}"#);
    assert_eq!(body(&settled(&t, r#""accept": true"#)), p("e"));
    let back = body(&settled(&t, r#""reject": true"#));
    assert_eq!(
        back.replace("<w:sdtContent/>", "<w:sdtContent></w:sdtContent>"),
        body(&file)
    );
    // Also as the last one, whose end stays.
    let file = with_body(&format!(
        "{}<w:p>{}</w:p>",
        p("a"),
        control("c", &run("Last"))
    ));
    let t = tracked(&file, r#"{"block": 2, "remove": true}"#);
    let text = body(&t);
    assert_eq!(
        text.matches("<w:customXmlDelRangeStart ").count(),
        2,
        "{text}"
    );
    assert_eq!(
        text.matches("<w:customXmlDelRangeEnd ").count(),
        2,
        "{text}"
    );
    assert_eq!(body(&settled(&t, r#""accept": true"#)), p("a"));
    assert_eq!(body(&settled(&t, r#""reject": true"#)), body(&file));
}

/// 3.
#[test]
fn settling_takes_no_longer_for_many_marks() {
    const MANY: usize = 12_000;
    let mut starts = String::new();
    let (mut ends, mut moves, mut controls) = (String::new(), String::new(), String::new());
    for i in 0..MANY {
        let n = i + 100;
        write!(starts, r#"<w:bookmarkStart w:id="{n}" w:name="_Toc{i}"/>"#).unwrap();
        write!(ends, r#"<w:bookmarkEnd w:id="{n}"/>"#).unwrap();
        write!(
            moves,
            r#"<w:moveFromRangeStart w:id="{n}" w:name="m{i}"/><w:moveFrom w:id="{}" w:author="B"><w:r><w:t>x</w:t></w:r></w:moveFrom>"#,
            n + MANY
        )
        .unwrap();
        write!(
            controls,
            r#"<w:customXmlDelRangeStart w:id="{n}" w:author="B"/>{}"#,
            control("t", "")
        )
        .unwrap();
    }
    let added = r#"<w:ins w:id="1" w:author="B"><w:r><w:t>i</w:t></w:r></w:ins>"#;
    let start = Instant::now();
    for (inside, how) in [
        (format!("{starts}{ends}"), r#""accept": true"#),
        (moves, r#""accept": true, "block": 1"#),
        (controls, r#""reject": true"#),
    ] {
        let file = with_body(&format!("<w:p>{inside}{added}</w:p>"));
        settled(&file, how);
    }
    let mut fields = String::new();
    for i in 0..MANY {
        fields += &form(&format!("D{i}"), "", &sign("end"));
    }
    let file = with_body(&format!("<w:p>{fields}</w:p>"));
    let error = try_edit(&file, r#""changes": [{"control": "nix", "text": "x"}]"#).unwrap_err();
    assert!(error.contains("\"D9\", …"), "{error}");
    assert!(
        start.elapsed() < Duration::from_secs(25),
        "{:?}",
        start.elapsed()
    );
}

/// 4.
#[test]
fn a_nested_field_can_be_taken_out_and_settled() {
    let nested = [
        sign("begin"),
        code(" IF "),
        sign("begin"),
        code(" PAGE "),
        sign("separate"),
        run("1"),
        sign("end"),
        code(" = 1 a b "),
        sign("separate"),
        run("a"),
        sign("end"),
    ]
    .concat();
    let file = with_body(&format!("{}<w:p>{nested}</w:p>{}", p("1"), p("3")));
    let t = tracked(&file, r#"{"block": 2, "remove": true}"#);
    assert_eq!(body(&settled(&t, r#""accept": true"#)), p("1") + &p("3"));
    assert_eq!(body(&settled(&t, r#""reject": true"#)), body(&file));
    edit(&t, r#""changes": [{"replace": {"3": "4"}}]"#);
    // A name that only half of a field makes up is still refused.
    let odd = [
        sign("begin"),
        format!(
            r#"<w:del w:id="3" w:author="B">{}</w:del>"#,
            "<w:r><w:delInstrText> IF </w:delInstrText></w:r>"
        ),
        format!(r#"<w:del w:id="4" w:author="B">{}</w:del>"#, sign("begin")),
        code(" INCLUDETEXT "),
        sign("end"),
        sign("end"),
    ]
    .concat();
    let file = with_body(&format!("<w:p>{odd}</w:p>{}", p("3")));
    let error = try_edit(&file, r#""changes": [{"replace": {"3": "4"}}]"#).unwrap_err();
    assert!(error.contains("field"), "{error}");
}

/// 5, 16 and 26.
#[test]
fn a_row_with_a_joined_cell_comes_back_as_it_was() {
    let cell = |props: &str, inner: &str| {
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/>{props}</w:tcPr><w:p>{inner}</w:p></w:tc>"#
        )
    };
    let held = format!(
        r#"<w:bookmarkStart w:id="3" w:name="bk"/>{}<w:ins w:id="5" w:author="Bob">{}</w:ins><w:bookmarkEnd w:id="3"/>"#,
        run("mm "),
        run("bob")
    );
    let file = with_body(&format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>{}"#,
        cell(r#"<w:vMerge w:val="restart"/>"#, &held),
        cell("", &run("a")),
        cell("<w:vMerge/>", ""),
        cell("", &run("b")),
        p("e")
    ));
    let t = tracked(&file, r#"{"table": 1, "row": 1, "remove": true}"#);
    let text = body(&t);
    unique_changes(&text);
    assert_eq!(text.matches("w:author=\"Bob\"").count(), 1, "{text}");
    let back = body(&settled(&t, r#""reject": true, "author": "Me""#));
    assert_eq!(
        back.replace("<w:trPr/>", "")
            .replace("<w:p/>", "<w:p></w:p>"),
        body(&file)
    );

    let error = |change: &str| try_edit(&file, &format!(r#""changes": [{change}]"#)).unwrap_err();
    let covered = error(r#"{"table": 1, "row": 2, "cell": 1, "text": "x"}"#);
    assert!(
        covered.contains("is joined with the cell above it"),
        "{covered}"
    );
    let none = error(r#"{"table": 1, "row": 2, "cell": 3, "text": "x"}"#);
    assert!(
        none.contains("there is no cell 3 in row 2 of table 1: the row has 2"),
        "{none}"
    );
}

/// 6.
#[test]
fn a_bookmark_in_the_result_of_a_field_stays_one() {
    let file = with_body(&format!(
        r#"<w:p>{}{}{}<w:bookmarkStart w:id="7" w:name="In"/>{}<w:bookmarkEnd w:id="7"/>{}</w:p>"#,
        sign("begin"),
        code(" REF tot "),
        sign("separate"),
        run("old words"),
        sign("end")
    ));
    let t = tracked(&file, r#"{"replace": {"words": "texts"}}"#);
    let text = body(&t);
    assert_eq!(text.matches("<w:bookmarkStart ").count(), 1, "{text}");
    assert_eq!(text.matches("<w:bookmarkEnd ").count(), 1, "{text}");
}

/// 7 and 24.
#[test]
fn placeholders_on_the_picture_itself_are_filled() {
    let (file, drawing) = pictured("{{ p | picture }}Photo");
    // Some programs write the text at both places.
    assert!(drawing.contains("<pic:cNvPr "));
    let both = match drawing.matches("{{ p").count() {
        1 => drawing.replacen(
            "<pic:cNvPr ",
            r#"<pic:cNvPr descr="{{ p | picture }}Photo" "#,
            1,
        ),
        _ => drawing,
    };
    let file = with_text(&file, &format!("<w:p><w:r>{both}</w:r></w:p>"));
    let out = edit(
        &file,
        r#""data": {"p": "new.png"}, "changes": [{"fill": true}]"#,
    );
    let text = part(&out, DOCUMENT);
    assert!(
        !text.contains("{{") && text.contains("descr=\"Photo\""),
        "{text}"
    );
    assert_eq!(media(&out), [solid_png(20, 20, [0, 0, 200, 255])]);

    let (file, drawing) = pictured("{{ p | picture }}{{ q | picture }}");
    let file = with_text(&file, &format!("<w:p><w:r>{drawing}</w:r></w:p>"));
    assert!(
        try_edit(
            &file,
            r#""data": {"p": "new.png", "q": "other.png"}, "changes": [{"fill": true}]"#
        )
        .is_err()
    );
}

/// 8.
#[test]
fn a_picture_in_a_text_box_is_exchanged_in_both_copies() {
    let (file, drawing) = pictured("Logo");
    let file = with_text(&file, &(boxed(&drawing) + &p("end")));
    let out = edit(&file, r#""changes": [{"image": "Logo", "src": "new.png"}]"#);
    assert_eq!(media(&out), [solid_png(20, 20, [0, 0, 200, 255])]);
}

/// 9.
#[test]
fn picture_controls_are_asked_before_a_picture_is_exchanged() {
    let (file, drawing) = pictured("Logo");
    let held = |props: &str| {
        with_text(
            &file,
            &format!(
                r#"<w:p><w:sdt><w:sdtPr><w:tag w:val="pic"/>{props}<w:picture/></w:sdtPr><w:sdtContent><w:r>{drawing}</w:r></w:sdtContent></w:sdt></w:p>"#
            ),
        )
    };
    let change = r#""changes": [{"image": "Logo", "src": "new.png"}]"#;
    let error = try_edit(&held(r#"<w:lock w:val="contentLocked"/>"#), change).unwrap_err();
    assert!(error.contains("locked"), "{error}");
    let bound =
        r#"<w:dataBinding w:xpath="/r/p" w:storeItemID="{11111111-2222-3333-4444-555555555555}"/>"#;
    let out = body(&edit(&held(bound), change));
    assert!(!out.contains("w:dataBinding"), "{out}");
    let out = body(&edit(&held("<w:showingPlcHdr/>"), change));
    assert!(!out.contains("w:showingPlcHdr"), "{out}");
}

/// 10.
#[test]
fn what_comes_and_goes_again_leaves_nothing() {
    let (file, drawing) = pictured("Logo");
    let file = with_text(
        &file,
        &format!("<w:p><w:r>{drawing}</w:r></w:p>{}", p("end")),
    );
    let out = edit(
        &file,
        r#""changes": [{"image": "Logo", "src": "new.png"}, {"image": 1, "src": "other.png"}]"#,
    );
    assert_eq!(media(&out), [solid_png(30, 20, [0, 200, 0, 255])]);
    let out = edit(
        &file,
        r#""changes": [{"image": "Logo", "src": "new.png"}, {"block": 1, "remove": true}]"#,
    );
    assert!(media(&out).is_empty());

    let table = made(r#"{"hieratic": 1, "content": [{"type": "table", "rows": [["a", "b"]]}]}"#);
    let out = edit(
        &table,
        r#""changes": [
          {"table": 1, "row": 1, "cell": 1, "content": [
            ["see ", {"type": "footnote", "text": "secret note"}, {"type": "link", "to": "https://gone.example/", "text": "link"}],
            {"type": "image", "src": "new.png"},
            {"type": "chart", "kind": "bar", "labels": ["x", "y"], "series": [{"name": "s", "values": [1, 2]}]}]},
          {"table": 1, "row": 1, "cell": 1, "content": ["plain"]}]"#,
    );
    let package = Package::open(&out);
    package.assert_sound();
    for (name, data) in &package.parts {
        assert!(
            !name.contains("media/") && !name.contains("chart"),
            "{name}"
        );
        let text = String::from_utf8_lossy(data);
        assert!(
            !text.contains("gone.example") && !text.contains("secret note"),
            "{name}"
        );
    }
}

/// 11.
#[test]
fn settling_leaves_the_empty_bookmarks_of_the_file() {
    let file = with_body(&format!(
        r#"<w:p><w:bookmarkStart w:id="1" w:name="_Toc1"/><w:bookmarkEnd w:id="1"/>{}</w:p><w:p><w:bookmarkStart w:id="2" w:name="_Toc2"/><w:ins w:id="9" w:author="Bob">{}</w:ins><w:bookmarkEnd w:id="2"/></w:p>"#,
        run("Head"),
        run("Gone")
    ));
    let out = body(&settled(&file, r#""reject": true"#));
    assert!(out.contains("_Toc1") && !out.contains("_Toc2"), "{out}");
    let out = body(&settled(&file, r#""accept": true"#));
    assert!(out.contains("_Toc1") && out.contains("_Toc2"), "{out}");
}

/// 12.
#[test]
fn a_drawing_in_an_old_picture_needs_a_picture_beside_it() {
    let (file, _) = pictured("Logo");
    let id = part(&file, DOCUMENT);
    let id = id
        .split("r:embed=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let file = with_text(
        &file,
        &format!(
            r#"<w:p><w:r><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" alt="Logo" style="width:40pt;height:20pt"><v:imagedata r:id="{id}"/></v:shape></w:pict></w:r></w:p>"#
        ),
    );
    // It is drawn as a bitmap where that can be done.
    edit(
        &file,
        r#""changes": [{"image": "Logo", "src": "mark.svg"}]"#,
    );
    // One filled with a pattern cannot be drawn.
    let error = try_edit(
        &file,
        r#""changes": [{"image": "Logo", "src": "data:image/svg+xml;base64,PHN2ZyB4bWxucz0naHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmcnIHZpZXdCb3g9JzAgMCA5IDknPjxkZWZzPjxwYXR0ZXJuIGlkPSdwJyB3aWR0aD0nMicgaGVpZ2h0PScyJz48cGF0aCBkPSdNMCAwaDF2MXonLz48L3BhdHRlcm4+PC9kZWZzPjxwYXRoIGQ9J00wIDBoOXY5eicgZmlsbD0ndXJsKCNwKScvPjwvc3ZnPg=="}]"#,
    )
    .unwrap_err();
    assert!(error.contains("fallback"), "{error}");
    edit(
        &file,
        r#""changes": [{"image": "Logo", "src": "mark.svg", "fallback": "new.png"}]"#,
    );
}

/// 13 and 27.
#[test]
fn changes_of_new_content_are_signed_and_leave_those_of_others_alone() {
    let bob = format!(
        r#"<w:p><w:pPr><w:jc w:val="right"/><w:rPr><w:ins w:id="9" w:author="Bob"/></w:rPr></w:pPr>{}</w:p>"#,
        run("two")
    );
    let held = format!(
        r#"<w:sdt><w:sdtPr><w:tag w:val="k"/></w:sdtPr><w:sdtContent>{}{bob}</w:sdtContent></w:sdt>"#,
        p("one")
    );
    let file = with_body(&format!("{}{held}{}", p("a"), p("e")));
    let new = r#"{"after": 1, "content": [{"type": "inserted", "content": ["IN"]}, ["x ", {"type": "deleted", "text": "g"}]]}"#;
    let out = body(&edit(&file, &format!(r#""changes": [{new}]"#)));
    assert!(out.contains(&held), "{out}");
    let out = body(&tracked(&file, new));
    assert!(!out.contains("w:author=\"Author\""), "{out}");
    let back = settled(&tracked(&file, new), r#""reject": true, "author": "Me""#);
    assert_eq!(body(&back), body(&file));
}

/// 14.
#[test]
fn rejecting_by_author_leaves_no_paragraph_behind_the_last_of_another() {
    let bob = |id: usize, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:rPr><w:ins w:id="{id}" w:author="Bob"/></w:rPr></w:pPr>{}</w:p>"#,
            run(text)
        )
    };
    let file = with_body(&format!(
        r#"{}<w:sdt><w:sdtPr><w:tag w:val="k"/></w:sdtPr><w:sdtContent>{}{}</w:sdtContent></w:sdt>{}"#,
        p("p"),
        bob(9, "one"),
        bob(8, "two"),
        p("e")
    ));
    for content in [r#"["n"]"#, r#"[{"type": "table", "rows": [["t1", "t2"]]}]"#] {
        let t = tracked(
            &file,
            &format!(r#"{{"control": "k", "content": {content}}}"#),
        );
        let back = settled(&t, r#""reject": true, "author": "Me""#);
        assert_eq!(Package::open(&back).text(), Package::open(&file).text());
        assert_eq!(body(&back).matches("<w:p>").count(), 4, "{}", body(&back));
    }
}

/// 17, 18 and 19.
#[test]
fn form_fields_are_changed_again_and_explained() {
    let line = |field: &str| with_body(&format!("<w:p>{field}</w:p>{}", p("e")));
    let shown = sign("separate") + &run("old");
    let file = line(&form("F", &shown, &sign("end")));
    let one = tracked(&file, r#"{"control": "F", "text": "Max"}"#);
    let two = tracked(&one, r#"{"control": "F", "text": "Zoe"}"#);
    let text = Package::open(&settled(&two, r#""accept": true"#)).text();
    assert!(text.contains("Zoe") && !text.contains("Max"), "{text}");
    let controls = inspected(&one)["controls"].clone();
    assert_eq!(controls.as_array().unwrap().len(), 1, "{controls}");
    let gone = tracked(&file, r#"{"block": 1, "remove": true}"#);
    let set = r#""changes": [{"control": "F", "text": "x"}]"#;
    let error = try_edit(&gone, set).unwrap_err();
    assert!(error.contains("deleted"), "{error}");

    let error = try_edit(&line(&form("F", &shown, "")), set).unwrap_err();
    assert!(error.contains("has no end"), "{error}");
    let link = format!(r#"<w:hyperlink w:anchor="x">{}</w:hyperlink>"#, sign("end"));
    let error = try_edit(&line(&form("F", &shown, &link)), set).unwrap_err();
    assert!(error.contains("ends inside of something else"), "{error}");

    let out = body(&edit(&line(&form("F", "", &sign("end"))), set));
    assert!(out.contains("<w:rPr><w:b/></w:rPr><w:t>x</w:t>"), "{out}");
}

/// 20, 21 and 26.
#[test]
fn what_inspect_says_can_be_used() {
    let file = with_body(&format!(
        r#"{}<w:customXmlInsRangeStart w:id="3" w:author="Bob"/><w:sdt><w:sdtPr><w:tag w:val="k"/></w:sdtPr><w:sdtContent><w:customXmlInsRangeEnd w:id="3"/>{}<w:customXmlInsRangeStart w:id="4" w:author="Bob"/></w:sdtContent></w:sdt><w:customXmlInsRangeEnd w:id="4"/>{}"#,
        p("a"),
        p("b"),
        p("c")
    ));
    let changes = inspected(&file)["tracked_changes"].clone();
    assert_eq!(changes[0]["author"], "Bob", "{changes}");
    let out = body(&settled(&file, r#""reject": true, "author": "Bob""#));
    assert!(!out.contains("<w:sdt>") && out.contains(&p("b")), "{out}");

    let file = made(r#"{"hieratic": 1, "page": {"footer": ["f"]}, "content": ["x"]}"#);
    let error = try_edit(
        &file,
        r#""changes": [{"in": "footer", "block": 7, "text": "x"}]"#,
    )
    .unwrap_err();
    assert!(
        error.contains("there is no block 7: the footer has 1"),
        "{error}"
    );
}

/// 22.
#[test]
fn a_picture_shown_twice_has_two_numbers() {
    let (file, drawing) = pictured("Logo");
    let file = with_text(&file, &format!("<w:p><w:r>{drawing}</w:r></w:p>{}", p("e")));
    let t = tracked(&file, r#"{"image": "Logo", "src": "new.png"}"#);
    let text = body(&t);
    let ids: Vec<&str> = text
        .split("<wp:docPr ")
        .skip(1)
        .map(|d| {
            d.split(" id=\"")
                .nth(1)
                .or(d.split("id=\"").nth(1))
                .unwrap()
        })
        .map(|d| d.split('"').next().unwrap())
        .collect();
    assert!(ids.len() == 2 && ids[0] != ids[1], "{ids:?}");
    let back = settled(&t, r#""reject": true"#);
    assert_eq!(body(&back), body(&file));
}

/// 25.
#[test]
fn a_part_with_signs_as_numbers_is_found() {
    let (file, drawing) = pictured("Logo");
    let file = with_text(&file, &format!("<w:p><w:r>{drawing}</w:r></w:p>"));
    let mut zip = hieratic::zip::ZipWriter::new();
    for entry in hieratic::zip::read(&file, hieratic::zip::ZipLimits::default()).unwrap() {
        let (mut name, mut data) = (entry.name.clone(), entry.data.clone());
        if name.starts_with("word/media/") {
            name = "word/media/a%20b.png".into();
        }
        if name.ends_with("document.xml.rels") {
            let text = String::from_utf8(data).unwrap();
            data = text
                .replace("media/image1.png", "media/a%2520b.png")
                .into_bytes();
        }
        zip.add(&name, &data).unwrap();
    }
    let out = edit(
        &zip.finish().unwrap(),
        r#""changes": [{"image": "Logo", "src": "new.png"}]"#,
    );
    assert_eq!(media(&out), [solid_png(20, 20, [0, 0, 200, 255])]);
}
