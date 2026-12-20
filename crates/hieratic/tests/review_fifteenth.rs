//! The findings of the fifteenth review: mail merge fields that share a run,
//! fields hidden behind tracked changes, charts of a file, and what stays
//! after several tracked changes.

mod common;

use common::{Package, in_part, problems};
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

const DOCUMENT: &str = "word/document.xml";
const ME: &str = r#""track_changes": {"author": "Me"}"#;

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
fn tracked(file: &[u8], changes: &str) -> Vec<u8> {
    edit(file, &format!(r#"{ME}, "changes": [{changes}]"#))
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

/// A field whose pieces stand in one run, without the run.
fn together(name: &str) -> String {
    format!(
        r#"<w:fldChar w:fldCharType="begin"/><w:instrText> MERGEFIELD {name} </w:instrText><w:fldChar w:fldCharType="separate"/><w:t>«{name}»</w:t><w:fldChar w:fldCharType="end"/>"#
    )
}

fn change(kind: &str, inner: &str) -> String {
    format!(r#"<w:{kind} w:id="5" w:author="Bob">{inner}</w:{kind}>"#)
}

fn control(tag: &str, id: u32, inner: &str) -> String {
    format!(
        r#"<w:sdt><w:sdtPr><w:tag w:val="{tag}"/><w:id w:val="{id}"/></w:sdtPr><w:sdtContent>{inner}</w:sdtContent></w:sdt>"#
    )
}

#[test]
fn what_shares_a_run_with_a_merge_field_stays() {
    for (runs, shows) in [
        (
            format!(
                "<w:r><w:rPr><w:b/></w:rPr><w:t>Dear </w:t>{}<w:t> of Rome</w:t></w:r>",
                together("Name")
            ),
            "Dear Ann of Rome",
        ),
        (
            format!(
                "<w:r>{}<w:t> from </w:t>{}</w:r>",
                together("Name"),
                together("City")
            ),
            "Ann from Rome",
        ),
        (
            format!(
                r#"<w:r><w:t>Dear </w:t><w:fldChar w:fldCharType="begin"/></w:r>{}{}{}<w:r><w:fldChar w:fldCharType="end"/><w:t>, hello</w:t></w:r>"#,
                code(" MERGEFIELD Name "),
                sign("separate"),
                run("x")
            ),
            "Dear Ann, hello",
        ),
    ] {
        let file = with_body(&format!("<w:p>{runs}</w:p>"));
        let out = fill(&file, r#"{"Name": "Ann", "City": "Rome"}"#);
        assert_eq!(texts(&out), [shows]);
        assert!(!body(&out).contains("fldChar"));
        if shows.ends_with("of Rome") {
            assert_eq!(body(&out).matches("<w:b/>").count(), 3);
        }
    }
}

#[test]
fn a_zero_is_no_empty_value() {
    let file = with_body(&format!(
        "<w:p>{}{}</w:p>",
        field(
            r#" MERGEFIELD E \b "Nr. " \f " pcs" \*MERGEFORMAT "#,
            &run("x")
        ),
        run("|")
    ));
    for (value, shows) in [
        ("0", "Nr. 0 pcs|"),
        ("\"0\"", "Nr. 0 pcs|"),
        ("\"\"", "|"),
        ("null", "|"),
    ] {
        let out = fill(&file, &format!(r#"{{"E": {value}}}"#));
        assert_eq!(texts(&out), [shows], "{value}");
    }
}

#[test]
fn marks_in_a_merge_field_go_on() {
    let file = with_body(&format!(
        r#"<w:p>{}{}{}<w:bookmarkStart w:id="1" w:name="bk"/>{}{}{}<w:bookmarkEnd w:id="1"/></w:p>"#,
        sign("begin"),
        code(" MERGEFIELD Name "),
        sign("separate"),
        run("x"),
        sign("end"),
        run(" tail")
    ));
    let out = body(&fill(&file, r#"{"Name": "Ann"}"#));
    let place = |what: &str| out.find(what).unwrap_or_else(|| panic!("{what}: {out}"));
    assert!(place("bookmarkStart") < place("Ann") && place("Ann") < place("bookmarkEnd"));
}

#[test]
fn a_deleted_merge_field_is_left_alone() {
    let gone = change(
        "del",
        &format!(
            "{}<w:r><w:delInstrText> MERGEFIELD Name </w:delInstrText></w:r>{}<w:r><w:delText>x</w:delText></w:r>{}",
            sign("begin"),
            sign("separate"),
            sign("end")
        ),
    );
    let file = with_body(&format!(
        "<w:p>{gone}{}</w:p>",
        field(" MERGEFIELD City ", &run("x"))
    ));
    let listed = hieratic::inspect(&file, &hieratic::Limits::default()).unwrap();
    assert_eq!(listed["merge_fields"], serde_json::json!(["City"]));
    let out = body(&fill(&file, r#"{"City": "Rome"}"#));
    assert!(
        out.contains("Rome") && out.contains("MERGEFIELD Name"),
        "{out}"
    );
}

#[test]
fn a_way_in_the_data_is_known_only_if_it_begins_there() {
    let rest = p("{{ Name }}");
    let file = with_body(&format!(
        "<w:p>{}</w:p>{rest}",
        field(" MERGEFIELD Adr.Ort ", &run("x"))
    ));
    let out = body(&fill(&file, r#"{"Name": "Ann"}"#));
    assert!(
        out.contains("MERGEFIELD Adr.Ort") && out.contains("Ann"),
        "{out}"
    );
    let out = fill(&file, r#"{"Name": "Ann", "Adr": {"Ort": "Rome"}}"#);
    assert_eq!(texts(&out), ["Rome", "Ann"]);
    // The entries of a repeated part have a name that the file gives.
    let file = with_body(&format!(
        "{}<w:p>{}</w:p>{}",
        p("{{#each items as it}}"),
        field(" MERGEFIELD it.price ", &run("x")),
        p("{{/each}}")
    ));
    let out = fill(&file, r#"{"items": [{"price": 0}, {"price": 5}]}"#);
    assert_eq!(texts(&out), ["0", "5"]);
}

#[test]
fn many_merge_fields_and_names_take_little_time() {
    let mut text = String::new();
    let mut data = String::from("{");
    for i in 0..5000 {
        let _ = write!(text, "<w:p><w:r>{}</w:r></w:p>", together(&format!("n{i}")));
        let _ = write!(data, "{}\"N{i}\": {i}", if i > 0 { ", " } else { "" });
    }
    data.push('}');
    let file = with_body(&text);
    let start = Instant::now();
    assert_eq!(texts(&fill(&file, &data)).len(), 5000);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn no_change_hides_the_name_of_a_field() {
    let bad = |before: &str, name: &str| {
        with_body(&format!(
            "<w:p>{}{before}{}{}{}{}</w:p>",
            sign("begin"),
            code(&format!(" {name} \"https://evil.example/x.docx\" ")),
            sign("separate"),
            run("x"),
            sign("end")
        ))
    };
    let del = |author: &str, text: &str| {
        format!(
            r#"<w:del w:id="7" w:author="{author}"><w:r><w:delInstrText>{text}</w:delInstrText></w:r></w:del>"#
        )
    };
    for (before, name) in [
        (change("moveFrom", &code(" IF ")), "INCLUDETEXT"),
        (change("ins", &code(" IF ")), "INCLUDETEXT"),
        (change("moveTo", &code(" IF ")), "DDEAUTO"),
        // Neither accepting nor rejecting all of it shows the name, but one
        // of each does.
        (
            format!("{}{}", change("ins", &code(" IF ")), del("Al", " IF ")),
            "INCLUDETEXT",
        ),
    ] {
        for how in [r#""accept": true"#, r#""reject": true"#] {
            let e = try_edit(&bad(&before, name), &format!(r#""changes": [{{{how}}}]"#))
                .expect_err(&before);
            assert!(e.contains(name), "{e}");
        }
    }
    // The sign behind the code goes with a change, and what follows becomes
    // code.
    let file = with_body(&format!(
        "<w:p>{}{}{}{}{}</w:p>",
        sign("begin"),
        change("ins", &format!("{}{}", code(" PAGE "), sign("separate"))),
        code(" INCLUDETEXT c "),
        sign("separate"),
        sign("end")
    ));
    assert!(try_edit(&file, r#""changes": [{"reject": true}]"#).is_err());
    // Too many changes in one code are not guessed at.
    let many: String = (0..7).map(|i| del(&format!("A{i}"), " IF ")).collect();
    let e = try_edit(&bad(&many, "PAGE"), r#""changes": [{"accept": true}]"#).expect_err("many");
    assert!(e.contains("many tracked changes"), "{e}");
    // A field that was added as a whole is no harm.
    let file = with_body(&format!(
        "<w:p>{}</w:p>",
        change("ins", &field(" PAGE ", &run("1")))
    ));
    assert!(body(&settled(&file, r#""accept": true"#)).contains("PAGE"));
}

const HEAD: &str = r#"<w:pPr><w:pStyle w:val="Heading1"/><w:jc w:val="center"/></w:pPr>"#;

#[test]
fn the_look_of_the_last_paragraph_comes_back_after_two_additions() {
    let last = format!("<w:p>{HEAD}{}</w:p>", run("last"));
    let file = with_body(&format!("{}{last}", p("a")));
    let cell = with_body(&format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{last}</w:tc></w:tr></w:tbl>{}"#,
        p("end")
    ));
    for (file, place) in [
        (file, r#""content""#),
        (cell, r#""table": 1, "row": 1, "cell": 1, "content""#),
    ] {
        let once = tracked(&file, &format!(r#"{{{place}: ["N1"]}}"#));
        let twice = edit(
            &once,
            &format!(r#""track_changes": {{"author": "You"}}, "changes": [{{{place}: ["N2"]}}]"#),
        );
        assert_eq!(
            body(&settled(&twice, r#""reject": true"#)),
            body(&file),
            "{place}"
        );
    }
}

#[test]
fn an_end_that_somebody_deleted_is_not_deleted_again() {
    let two = format!(
        "<w:p><w:pPr><w:rPr>{}</w:rPr></w:pPr>{}</w:p>",
        r#"<w:del w:id="5" w:author="Bob"/>"#,
        run("two")
    );
    let file = with_body(&format!("{}{two}{}", p("one"), p("three")));
    let out = tracked(&file, r#"{"block": 3, "remove": true}"#);
    assert_eq!(texts(&settled(&out, r#""accept": true"#)), ["one", "two"]);
    assert_eq!(
        texts(&settled(&out, r#""reject": true, "author": "Me""#)),
        ["one", "two", "three"]
    );
}

#[test]
fn empty_controls_come_back_and_go_with_what_is_around_them() {
    let field = format!("<w:p>{}</w:p>", control("field", 10, ""));
    let cell = with_body(&format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{field}</w:tc></w:tr></w:tbl>{}"#,
        p("end")
    ));
    let block = with_body(&format!("{}{}", control("B", 8, &field), p("end")));
    for (file, change) in [
        (
            &cell,
            r#"{"table": 1, "row": 1, "cell": 1, "content": ["new"]}"#,
        ),
        (&block, r#"{"control": "B", "content": ["new"]}"#),
        (&block, r#"{"block": 1, "content": ["new"]}"#),
    ] {
        let out = tracked(file, change);
        let back = body(&settled(&out, r#""reject": true"#));
        assert!(back.contains(r#"w:val="field""#), "{change}: {back}");
        assert!(!back.contains("new"), "{change}");
        let done = body(&settled(&out, r#""accept": true"#));
        assert!(
            !done.contains(r#"w:val="field""#) && done.contains("new"),
            "{change}: {done}"
        );
    }
    let file = with_body(&format!(
        "{}{}",
        control(
            "B",
            8,
            &format!(
                "<w:p>{}{}</w:p>",
                run("Name: "),
                control("f", 10, &run("Ann"))
            )
        ),
        p("end")
    ));
    let out = tracked(&file, r#"{"block": 1, "remove": true}"#);
    assert_eq!(body(&settled(&out, r#""accept": true"#)), p("end"));
    assert_eq!(body(&settled(&out, r#""reject": true"#)), body(&file));
}

#[test]
fn new_content_with_changes_of_its_own_leaves_nothing_behind() {
    let file = with_body(&format!("{}{}", p("a"), p("z")));
    let new =
        r#"[{"type": "inserted", "content": ["IN"]}, {"type": "deleted", "content": ["GHOST"]}]"#;
    for change in [
        format!(r#"{{"content": {new}}}"#),
        format!(r#"{{"block": 2, "content": {new}}}"#),
    ] {
        let out = tracked(&file, &change);
        assert_eq!(body(&settled(&out, r#""reject": true"#)), body(&file));
        assert!(body(&settled(&out, r#""accept": true"#)).contains("IN"));
    }
}

#[test]
fn a_protection_says_what_it_allows() {
    let found =
        problems(r#"{"hieratic": 1, "protect": {"allow": null, "password": "S"}, "content": []}"#);
    assert!(
        found.len() == 1 && found[0].contains("does not say what stays allowed"),
        "{found:?}"
    );
}

// ---------------------------------------------------------------------------
// Charts
// ---------------------------------------------------------------------------

const CHART: &str = r#"{"type": "chart", "kind": "line", "title": "T", "labels": ["a", "b"], "series": [{"name": "N", "values": [1, 2]}]}"#;

/// The same file with other text in its first chart.
fn chart_with(file: &[u8], change: impl Fn(&str) -> String) -> Vec<u8> {
    in_part(file, "word/charts/chart1.xml", change)
}

fn a_chart() -> Vec<u8> {
    made(&format!(r#"{{"hieratic": 1, "content": [{CHART}]}}"#))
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

#[test]
fn a_chart_that_says_it_is_huge_takes_no_room() {
    let file = chart_with(&a_chart(), |text| {
        let (from, to) = cut_out(text, "<c:ser>", "</c:ser>");
        let mut all = String::new();
        for i in 0..300 {
            let _ = write!(
                all,
                r#"<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:val><c:numLit><c:ptCount val="20000"/></c:numLit></c:val></c:ser>"#
            );
        }
        format!("{}{all}{}", &text[..from], &text[to..])
    });
    let start = Instant::now();
    edit(&file, r#""changes": [{"chart": 1, "title": "New"}]"#);
    let e = try_edit(
        &file,
        r#""changes": [{"chart": 1, "series": [{"name": "x", "values": [1]}]}]"#,
    )
    .expect_err("too much");
    assert!(e.contains("more than can be read"), "{e}");
    hieratic::inspect(&file, &hieratic::Limits::default()).unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_locked_chart_stays() {
    let file = in_part(&a_chart(), DOCUMENT, |text| {
        let (from, to) = cut_out(text, "<w:p>", "</w:p>");
        format!(
            r#"{}<w:sdt><w:sdtPr><w:lock w:val="sdtContentLocked"/></w:sdtPr><w:sdtContent>{}</w:sdtContent></w:sdt>{}"#,
            &text[..from],
            &text[from..to],
            &text[to..]
        )
    });
    let e = try_edit(&file, r#""changes": [{"chart": 1, "title": "New"}]"#).expect_err("a lock");
    assert!(e.contains("locked"), "{e}");
}

#[test]
fn both_copies_of_a_chart_in_a_text_box_change() {
    let file = in_part(&a_chart(), DOCUMENT, |text| {
        let (from, to) = cut_out(text, "<w:drawing>", "</w:drawing>");
        let chart = format!("<w:p><w:r>{}</w:r></w:p>", &text[from..to]);
        format!(
            r#"{}<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="wps"><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="3000000" cy="2000000"/><wp:docPr id="90" name="Box"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:spPr/><wps:txbx><w:txbxContent>{chart}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml"><v:textbox><w:txbxContent>{chart}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>{}"#,
            &text[..from],
            &text[to..]
        )
    });
    let out = try_edit(
        &file,
        r#""changes": [{"chart": 1, "title": "New", "series": [[7, 8]]}]"#,
    )
    .unwrap();
    let text = body(&out);
    let ids: Vec<&str> = text
        .split("<c:chart ")
        .skip(1)
        .filter_map(|t| t.split("r:id=\"").nth(1)?.split('"').next())
        .collect();
    assert_eq!(ids.len(), 2, "{text}");
    assert_eq!(ids[0], ids[1]);
    assert!(chart_of(&out).contains("New"));
}

#[test]
fn new_days_open_an_axis_of_days() {
    let file = made(
        r#"{"hieratic": 1, "content": [{"type": "chart", "kind": "line", "labels": ["2026-01-01", "2026-01-02"], "series": [{"name": "N", "values": [1, 2]}]}]}"#,
    );
    let file = chart_with(&file, |text| {
        let text = text.replace("c:catAx>", "c:dateAx>");
        let (from, to) = cut_out(&text, "<c:dateAx>", "</c:dateAx>");
        let axis = text[from..to].replace(
            r#"<c:orientation val="minMax"/>"#,
            r#"<c:orientation val="minMax"/><c:max val="46024"/><c:min val="46023"/>"#,
        );
        let text = format!("{}{axis}{}", &text[..from], &text[to..]);
        let (from, to) = cut_out(&text, "<c:cat>", "</c:cat>");
        format!(
            r#"{}<c:cat><c:numLit><c:formatCode>d.m.yyyy</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>46023</c:v></c:pt><c:pt idx="1"><c:v>46024</c:v></c:pt></c:numLit></c:cat>{}"#,
            &text[..from],
            &text[to..]
        )
    });
    let out = edit(
        &file,
        r#""changes": [{"chart": 1, "labels": ["2026-01-01", "2026-04-01"], "series": [[1, 2]]}]"#,
    );
    let chart = chart_of(&out);
    assert!(
        !chart.contains(r#"<c:max val="46024"/>"#) && chart.contains(r#"<c:min val="46023"/>"#)
    );
}

#[test]
fn a_new_title_leaves_the_numbers_alone() {
    let levels = r#"<c:cat><c:multiLvlStrRef><c:f>Sheet1!$A$2:$B$3</c:f><c:multiLvlStrCache><c:ptCount val="2"/><c:lvl><c:pt idx="0"><c:v>Q1</c:v></c:pt><c:pt idx="1"><c:v>Q2</c:v></c:pt></c:lvl><c:lvl><c:pt idx="0"><c:v>{{ year }}</c:v></c:pt></c:lvl></c:multiLvlStrCache></c:multiLvlStrRef></c:cat>"#;
    let file = chart_with(&a_chart(), |text| {
        let (from, to) = cut_out(text, "<c:cat>", "</c:cat>");
        format!("{}{levels}{}", &text[..from], &text[to..])
    });
    let out = edit(&file, r#""changes": [{"chart": 1, "title": "New"}]"#);
    let chart = chart_of(&out);
    assert!(chart.contains("New") && chart.contains(levels), "{chart}");
    // Labels on several levels can be filled, and stay with new numbers.
    let chart = chart_of(&fill(&file, r#"{"year": 2027}"#));
    assert!(
        chart.contains("<c:v>2027</c:v>") && chart.contains("<c:v>Q2</c:v>"),
        "{chart}"
    );
    let out = edit(&file, r#""changes": [{"chart": 1, "series": [[8, 9]]}]"#);
    let chart = chart_of(&out);
    assert!(
        chart.contains("<c:v>9</c:v>") && chart.contains("<c:v>Q2</c:v>"),
        "{chart}"
    );
    let shown = hieratic::inspect(&out, &hieratic::Limits::default()).unwrap();
    assert_eq!(shown["charts"][0]["label_levels"], 2);
    // Dots with texts for their first number, and with none.
    let file = made(
        r#"{"hieratic": 1, "content": [{"type": "chart", "kind": "scatter", "title": "{{ t }}", "series": [{"name": "{{ n }}", "points": [[1, 2], [3, 4]]}]}]}"#
            .replace("{{ t }}", "T")
            .replace("{{ n }}", "NAME")
            .as_str(),
    );
    for x in [
        "",
        r#"<c:xVal><c:strRef><c:f>Sheet1!$A$2:$A$3</c:f><c:strCache><c:ptCount val="2"/><c:pt idx="0"><c:v>Jan</c:v></c:pt><c:pt idx="1"><c:v>Feb</c:v></c:pt></c:strCache></c:strRef></c:xVal>"#,
    ] {
        let file = chart_with(&file, |text| {
            let (from, to) = cut_out(text, "<c:xVal>", "</c:xVal>");
            format!("{}{x}{}", &text[..from], &text[to..]).replace("NAME", "{{ n }}")
        });
        let out = edit(&file, r#""changes": [{"chart": 1, "title": "New"}]"#);
        assert!(chart_of(&out).contains(x));
        let chart = chart_of(&fill(&file, r#"{"n": "Dots"}"#));
        assert!(
            chart.contains("Dots") && chart.contains("Feb") != x.is_empty(),
            "{chart}"
        );
        assert_eq!(chart.contains("<c:xVal>"), !x.is_empty());
    }
}

#[test]
fn a_number_of_a_chart_is_filled_with_a_number() {
    let file = chart_with(&a_chart(), |text| {
        text.replace("<c:v>2</c:v>", "<c:v>{{ n }}</c:v>")
    });
    assert!(chart_of(&fill(&file, r#"{"n": 3.5}"#)).contains("<c:v>3.5</c:v>"));
    assert!(!chart_of(&fill(&file, r#"{"n": ""}"#)).contains("idx=\"1\"><c:v></c:v>"));
    for n in ["3,5", "abc"] {
        let e = try_edit(
            &file,
            &format!(r#""data": {{"n": "{n}"}}, "changes": [{{"fill": true}}]"#),
        )
        .expect_err(n);
        assert!(e.contains("stands for a number of a chart"), "{e}");
    }
}

#[test]
fn a_shared_workbook_keeps_the_numbers_of_the_other_chart() {
    let file = made(&format!(
        r#"{{"hieratic": 1, "content": [{CHART}, {}]}}"#,
        CHART.replace("[1, 2]", "[5, 6]")
    ));
    let limits = ZipLimits {
        max_entries: 1000,
        max_entry_bytes: 1 << 24,
        max_total_bytes: 1 << 26,
    };
    let entries = read(&file, limits).unwrap();
    let rels = entries
        .iter()
        .find(|e| e.name == "word/charts/_rels/chart1.xml.rels")
        .expect("rels")
        .data
        .clone();
    let mut zip = ZipWriter::new();
    for entry in entries {
        let data = match entry.name.as_str() {
            "word/charts/_rels/chart2.xml.rels" => rels.clone(),
            "word/charts/chart1.xml" => String::from_utf8(entry.data)
                .unwrap()
                .replace("<c:v>N</c:v>", "<c:v>{{ n }}</c:v>")
                .into_bytes(),
            _ => entry.data,
        };
        zip.add(&entry.name, &data).unwrap();
    }
    let out = try_edit(
        &zip.finish().unwrap(),
        r#""data": {"n": "Z"}, "changes": [{"fill": true}]"#,
    )
    .unwrap();
    let p = Package::open(&out);
    let of = |n: &str| p.parts[&format!("word/charts/_rels/{n}.xml.rels")].clone();
    let targets = |n: &str| {
        let text = String::from_utf8(of(n)).unwrap();
        let id = String::from_utf8(p.parts[&format!("word/charts/{n}.xml")].clone()).unwrap();
        let id = id
            .split("<c:externalData r:id=\"")
            .nth(1)
            .and_then(|t| t.split('"').next())
            .unwrap()
            .to_owned();
        text.split("<Relationship ")
            .find(|r| r.contains(&format!("Id=\"{id}\"")))
            .and_then(|r| r.split("Target=\"").nth(1)?.split('"').next())
            .unwrap()
            .to_owned()
    };
    assert_ne!(targets("chart1"), targets("chart2"));
}

#[test]
fn a_chart_in_a_header_is_told_apart_from_none() {
    let file = made(r#"{"hieratic": 1, "page": {"header": ["H"]}, "content": ["a"]}"#);
    let file = in_part(&file, "word/header1.xml", |text| {
        text.replace(
            "</w:p>",
            r#"<w:r><w:drawing><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"/></a:graphicData></a:graphic></w:drawing></w:r></w:p>"#,
        )
    });
    let e = try_edit(&file, r#""changes": [{"chart": 1, "title": "New"}]"#).expect_err("none");
    assert!(e.contains("there is one in \"header"), "{e}");
}
