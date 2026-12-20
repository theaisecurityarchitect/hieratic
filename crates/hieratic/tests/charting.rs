//! Other numbers and texts in the charts of an existing file, and
//! placeholders in its charts and diagrams.

mod common;

use common::Package;
use hieratic::xml::Element;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Limits, Options};

fn options(file: &[u8], data: Option<&str>) -> Options {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    Options {
        files,
        data: data.map(|d| serde_json::from_str(d).unwrap()),
        ..Options::default()
    }
}

fn made(json: &str) -> Vec<u8> {
    hieratic::render(json.as_bytes(), &options(b"", None)).unwrap_or_else(|e| panic!("{e}"))
}

fn try_edit(file: &[u8], rest: &str, data: Option<&str>) -> Result<Vec<u8>, Vec<String>> {
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options(file, data))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn opened(file: &[u8]) -> Package {
    let p = Package::open(file);
    p.assert_sound();
    for (name, data) in &p.parts {
        assert!(!data.contains(&1u8) || !name.ends_with(".xml"), "{name}");
    }
    p
}

fn edit(file: &[u8], rest: &str) -> Package {
    opened(&try_edit(file, rest, None).unwrap_or_else(|e| panic!("{e:?}")))
}

fn refused(file: &[u8], rest: &str, says: &str) {
    let e = try_edit(file, rest, None).expect_err(says).join("\n");
    assert!(e.contains(says), "{e}");
}

/// The same file with other text in some of its parts.
fn with(file: &[u8], change: impl Fn(&str, String) -> String) -> Vec<u8> {
    let limits = ZipLimits {
        max_entries: 1000,
        max_entry_bytes: 1 << 24,
        max_total_bytes: 1 << 26,
    };
    let mut zip = ZipWriter::new();
    for entry in read(file, limits).unwrap() {
        let data = match String::from_utf8(entry.data.clone()) {
            Ok(text) => change(&entry.name, text).into_bytes(),
            Err(_) => entry.data,
        };
        zip.add(&entry.name, &data).unwrap();
    }
    zip.finish().unwrap()
}

/// The charts in the order in which they stand in the text.
fn charts(p: &Package) -> Vec<Element> {
    let rels = p.xml("word/_rels/document.xml.rels");
    p.xml("word/document.xml")
        .descendants("c:chart")
        .iter()
        .map(|c| {
            let target = rels
                .elements()
                .find(|r| r.attr("Id") == c.attr("r:id"))
                .and_then(|r| r.attr("Target"))
                .unwrap();
            p.xml(&format!("word/{}", target.trim_start_matches("/word/")))
        })
        .collect()
}

/// The texts of all values below elements of a name.
fn values(chart: &Element, name: &str) -> Vec<Vec<String>> {
    chart
        .descendants(name)
        .iter()
        .map(|e| e.descendants("c:v").iter().map(|v| v.text()).collect())
        .collect()
}

fn title(chart: &Element) -> String {
    let title = chart.descendants("c:title");
    title
        .first()
        .map(|t| t.descendants("a:t").iter().map(|t| t.text()).collect())
        .unwrap_or_default()
}

fn alts(p: &Package) -> Vec<String> {
    p.xml("word/document.xml")
        .descendants("wp:docPr")
        .iter()
        .map(|e| e.attr("descr").unwrap_or_default().to_owned())
        .collect()
}

const COLUMNS: &str = r#"{"type": "chart", "kind": "column", "title": "Sales", "labels": ["Jan", "Feb"],
    "series": [{"name": "North", "values": [1, 2]}, {"name": "South", "values": [3, 4]}]}"#;

fn file(content: &str) -> Vec<u8> {
    made(&format!(
        r#"{{"hieratic": 1, "content": ["Before.", {content}, "After."]}}"#
    ))
}

#[test]
fn numbers_names_and_title_change_and_the_look_stays() {
    let base = file(COLUMNS);
    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "labels": ["A", "B", "C"], "title": "Orders",
            "series": [[5, null, 7.5], {"name": "East", "values": [8, 9, 10]}, {"name": "West", "values": [1, 1, 1]}]}]"#,
    );
    let all = charts(&p);
    let chart = &all[0];
    assert_eq!(title(chart), "Orders");
    assert_eq!(values(chart, "c:val")[0], ["5", "7.5"]);
    assert_eq!(values(chart, "c:val")[1], ["8", "9", "10"]);
    assert_eq!(values(chart, "c:cat")[2], ["A", "B", "C"]);
    assert_eq!(
        values(chart, "c:tx")[1..],
        [["North"], ["East"], ["West"]].map(|n| n.map(str::to_owned).to_vec())
    );
    // Each has a colour of its own, the first two those they had.
    let colours: Vec<String> = chart
        .descendants("c:ser")
        .iter()
        .map(|s| s.descendants("a:schemeClr")[0].attr("val").unwrap().into())
        .collect();
    assert_eq!(colours, ["accent1", "accent2", "accent3"]);
    // The old chart and its workbook are gone, and the words for those who
    // cannot see it tell the new numbers.
    for folder in ["word/charts/chart", "word/embeddings/"] {
        let n = p
            .parts
            .iter()
            .filter(|(n, _)| n.starts_with(folder))
            .count();
        assert_eq!(n, 1, "{folder}");
    }
    assert_eq!(
        alts(&p),
        ["Orders. North: A 5; C 7.5. East: A 8; B 9; C 10. West: A 1; B 1; C 1."]
    );
}

#[test]
fn the_workbook_says_the_same_as_the_chart() {
    let p = edit(
        &file(COLUMNS),
        r#""changes": [{"chart": "Sales", "labels": ["A & B"], "series": [[5], [6]]}]"#,
    );
    let book = p
        .parts
        .iter()
        .find(|(n, _)| n.ends_with(".xlsx"))
        .map(|(_, d)| d.clone())
        .unwrap();
    let sheet = Package::open(&book);
    let sheet = sheet.xml("xl/worksheets/sheet1.xml");
    let cells: Vec<String> = sheet.descendants("c").iter().map(|c| c.text()).collect();
    assert_eq!(cells, ["North", "South", "A & B", "5", "6"]);
}

#[test]
fn a_chart_is_named_by_number_title_or_alternative_text() {
    let base = file(&format!(
        r#"{COLUMNS}, {{"type": "chart", "kind": "pie", "alt": "Shares", "labels": ["A", "B"], "series": [{{"name": "S", "values": [1, 2]}}]}}"#
    ));
    for which in ["2", "\"Shares\""] {
        let p = edit(
            &base,
            &format!(r#""changes": [{{"chart": {which}, "series": [[7, 8]]}}]"#),
        );
        assert_eq!(values(&charts(&p)[1], "c:val"), [["7", "8"]]);
        assert_eq!(values(&charts(&p)[0], "c:val")[0], ["1", "2"]);
        // What somebody wrote stays.
        assert_eq!(alts(&p)[1], "Shares");
    }
    refused(
        &base,
        r#""changes": [{"chart": 3, "title": "x"}]"#,
        "there is no chart 3: 2 stand there",
    );
    refused(
        &base,
        r#""changes": [{"chart": "None", "title": "x"}]"#,
        "there are: ",
    );
    let twice = file(&format!("{COLUMNS}, {COLUMNS}"));
    refused(
        &twice,
        r#""changes": [{"chart": "Sales", "title": "x"}]"#,
        "several charts are called",
    );
    refused(
        &file("\"x\""),
        r#""changes": [{"chart": 1, "title": "x"}]"#,
        "the file has no chart",
    );
}

#[test]
fn a_chart_changes_twice_and_leaves_one_part() {
    let p = edit(
        &file(COLUMNS),
        r#""changes": [{"chart": 1, "title": "One"}, {"chart": 1, "series": [[7, 8], [9, 10]]}, {"chart": "One", "title": ""}]"#,
    );
    let all = charts(&p);
    assert_eq!(title(&all[0]), "");
    assert_eq!(values(&all[0], "c:val")[1], ["9", "10"]);
    for folder in ["word/charts/chart", "word/embeddings/"] {
        let n = p
            .parts
            .iter()
            .filter(|(n, _)| n.starts_with(folder))
            .count();
        assert_eq!(n, 1, "{folder}");
    }
}

#[test]
fn a_tracked_change_shows_the_old_chart_beside_the_new_one() {
    let base = file(COLUMNS);
    let new = try_edit(
        &base,
        r#""track_changes": {"author": "Ann"}, "changes": [{"chart": 1, "series": [[7, 8], [9, 10]]}]"#,
        None,
    )
    .unwrap();
    let p = opened(&new);
    assert_eq!(charts(&p).len(), 2);
    let root = p.xml("word/document.xml");
    assert_eq!(root.descendants("w:ins").len(), 1);
    assert_eq!(root.descendants("w:del").len(), 1);
    let old = edit(&new, r#""changes": [{"reject": true}]"#);
    assert_eq!(values(&charts(&old)[0], "c:val")[0], ["1", "2"]);
    let kept = edit(&new, r#""changes": [{"accept": true}]"#);
    assert_eq!(values(&charts(&kept)[0], "c:val")[0], ["7", "8"]);
    for p in [old, kept] {
        assert_eq!(charts(&p).len(), 1);
        let n = p
            .parts
            .iter()
            .filter(|(n, _)| n.starts_with("word/charts/chart"))
            .count();
        assert_eq!(n, 1);
    }
}

#[test]
fn dots_and_circles_have_points() {
    let base = file(
        r#"{"type": "chart", "kind": "scatter", "series": [{"name": "S", "points": [[1, 2], [3, 4]]}]},
           {"type": "chart", "kind": "bubble", "series": [{"name": "B", "points": [[1, 2, 3]]}]}"#,
    );
    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "series": [{"points": [[5, 6], [7, 8], [9, 10]]}]},
            {"chart": 2, "series": [{"x": [1, 2], "values": [3, 4], "sizes": [5, 6]}]}]"#,
    );
    let all = charts(&p);
    assert_eq!(values(&all[0], "c:xVal"), [["5", "7", "9"]]);
    assert_eq!(values(&all[0], "c:yVal"), [["6", "8", "10"]]);
    assert_eq!(values(&all[1], "c:bubbleSize"), [["5", "6"]]);
    for (change, says) in [
        (
            r#"{"chart": 1, "series": [[1, 2]]}"#,
            "two numbers for each dot",
        ),
        (
            r#"{"chart": 2, "series": [{"points": [[1, 2]]}]}"#,
            "three numbers for each dot",
        ),
        (
            r#"{"chart": 1, "series": [{"points": [[1, 2, 3]]}]}"#,
            "have none",
        ),
        (r#"{"chart": 1, "labels": ["a"]}"#, "has no labels"),
    ] {
        refused(&base, &format!(r#""changes": [{change}]"#), says);
    }
}

#[test]
fn what_does_not_fit_is_refused() {
    let base = file(COLUMNS);
    for (change, says) in [
        (r#"{"chart": 1}"#, "nothing that is to change"),
        (
            r#"{"chart": 1, "series": [[1]]}"#,
            "has 1 value, and the labels are 2",
        ),
        (
            r#"{"chart": 1, "labels": ["a"]}"#,
            "has 2 values, and there is one label",
        ),
        (
            r#"{"chart": 1, "series": [[1, 2], [1, 2], [1, 2]]}"#,
            "has no name",
        ),
        (
            r#"{"chart": 1, "series": [{"points": [[1, 2]]}]}"#,
            "the chart has labels",
        ),
        (
            r#"{"chart": 1, "series": [{"values": [1, "2"]}]}"#,
            "a number",
        ),
        (
            r#"{"chart": 1, "series": [{"values": [1, 2], "color": "red"}]}"#,
            "does not have the property",
        ),
        (r#"{"chart": 1, "series": []}"#, "empty"),
        (r#"{"chart": 1, "series": [[1e300, 2]]}"#, "1e15"),
        (
            r#"{"chart": 1, "labels": ["a", "b"], "categories": ["a", "b"]}"#,
            "another word",
        ),
        (
            r#"{"chart": 1, "title": "x", "text": "y"}"#,
            "does not go with",
        ),
        (r#"{"chart": 1, "title": "a\nb"}"#, "one line"),
    ] {
        refused(&base, &format!(r#""changes": [{change}]"#), says);
    }
    let odd = with(&base, |name, text| {
        match name.starts_with("word/charts/chart") {
            true => text.replace(
                "<c:strCache><c:ptCount val=\"2\"/>",
                "<c:strCache><c:ptCount val=\"2000000000\"/>",
            ),
            false => text,
        }
    });
    refused(
        &odd,
        r#""changes": [{"chart": 1, "series": [[1, 2], [3, 4]]}]"#,
        "more than can be read",
    );
}

/// Changes a file and gives what was said about it.
fn told(file: &[u8], rest: &str) -> (Package, String) {
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    let (bytes, said) = hieratic::render_and_warn(json.as_bytes(), &options(file, None))
        .unwrap_or_else(|e| panic!("{e}"));
    if let Some(folder) = std::env::var_os("HIERATIC_KEEP") {
        let name = format!("charting-{:x}.docx", rest.len() * 31 + bytes.len());
        std::fs::write(std::path::Path::new(&folder).join(name), &bytes).unwrap();
    }
    let said: Vec<String> = said.iter().map(ToString::to_string).collect();
    (opened(&bytes), said.join("\n"))
}

/// A file whose chart has error bars with numbers of their own and labels
/// with texts from cells, and shows a pivot table.
fn odd() -> Vec<u8> {
    let list = |tag: &str, a: &str, b: &str| {
        format!(
            "<c:{tag}><c:numRef><c:f>Sheet1!$E$2:$E$3</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"2\"/><c:pt idx=\"0\"><c:v>{a}</c:v></c:pt><c:pt idx=\"1\"><c:v>{b}</c:v></c:pt></c:numCache></c:numRef></c:{tag}>"
        )
    };
    let label = |i: usize| {
        format!(
            "<c:dLbl><c:idx val=\"{i}\"/><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:fld id=\"{{4B484552-0000-4000-8006-00000000000{i}}}\" type=\"CELLRANGE\"><a:rPr lang=\"en-US\"/><a:pPr/><a:t>[CELLRANGE]</a:t></a:fld><a:endParaRPr lang=\"en-US\"/></a:p></c:rich></c:tx><c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/><c:extLst><c:ext uri=\"{{CE6537A1-D6FC-4f65-9D91-7224C49458BB}}\" xmlns:c15=\"http://schemas.microsoft.com/office/drawing/2012/chart\"><c15:dlblFieldTable/><c15:showDataLabelsRange val=\"1\"/></c:ext></c:extLst></c:dLbl>"
        )
    };
    let looks = format!(
        "<c:dLbls>{}{}<c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/><c:extLst><c:ext uri=\"{{CE6537A1-D6FC-4f65-9D91-7224C49458BB}}\" xmlns:c15=\"http://schemas.microsoft.com/office/drawing/2012/chart\"><c15:showDataLabelsRange val=\"1\"/></c:ext></c:extLst></c:dLbls><c:errBars><c:errBarType val=\"both\"/><c:errValType val=\"cust\"/><c:noEndCap val=\"0\"/>{}{}</c:errBars><c:cat>",
        label(0),
        label(1),
        list("plus", "0.5", "0.25"),
        list("minus", "0.1", "0.2"),
    );
    let range = "</c:val><c:extLst><c:ext uri=\"{02D57815-91ED-43cb-92C2-25804820EDAC}\" xmlns:c15=\"http://schemas.microsoft.com/office/drawing/2012/chart\"><c15:datalabelsRange><c15:f>Sheet1!$F$2:$F$3</c15:f><c15:dlblRangeCache><c:ptCount val=\"2\"/><c:pt idx=\"0\"><c:v>low</c:v></c:pt><c:pt idx=\"1\"><c:v>high</c:v></c:pt></c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst></c:ser>";
    with(&file(COLUMNS), |name, text| {
        match name.starts_with("word/charts/chart") {
            true => text
                .replacen("<c:cat>", &looks, 1)
                .replacen("</c:val></c:ser>", range, 1)
                .replace(
                    "<c:chart>",
                    "<c:pivotSource><c:name>x</c:name><c:fmtId val=\"0\"/></c:pivotSource><c:chart>",
                ),
            false => text,
        }
    })
}

#[test]
fn error_bars_and_labels_from_cells_take_new_values() {
    let base = odd();
    // What inspect lists can be given back.
    let found = hieratic::inspect(&base, &Limits::default()).unwrap();
    let first = &found["charts"][0]["series"][0];
    assert_eq!(first["errors"]["plus"], serde_json::json!([0.5, 0.25]));
    assert_eq!(first["label_texts"], serde_json::json!(["low", "high"]));

    let (p, said) = told(
        &base,
        r#""changes": [{"chart": 1, "labels": ["a", "b", "c"], "series": [
            {"values": [1, 2, 3], "errors": [0.1, null, 0.3], "label_texts": ["x", "y", "z"]},
            [4, 5, 6]]}]"#,
    );
    assert!(
        said.contains("pivot table") && said.lines().count() == 1,
        "{said}"
    );
    let all = charts(&p);
    let chart = &all[0];
    assert!(chart.descendants("c:pivotSource").is_empty());
    assert_eq!(values(chart, "c:plus"), [["0.1", "0.3"]]);
    assert_eq!(values(chart, "c:minus"), [["0.1", "0.3"]]);
    assert_eq!(values(chart, "c15:dlblRangeCache"), [["x", "y", "z"]]);
    let labels: Vec<&str> = chart
        .descendants("c:dLbl")
        .iter()
        .map(|l| l.child("c:idx").unwrap().attr("val").unwrap())
        .collect();
    assert_eq!(labels, ["0", "1", "2"]);

    // Those that nobody gave go, and that is said.
    let (p, said) = told(
        &base,
        r#""changes": [{"chart": 1, "series": [[1, 2], [4, 5]]}]"#,
    );
    assert!(
        said.contains("\"errors\"") && said.contains("\"label_texts\""),
        "{said}"
    );
    let all = charts(&p);
    assert!(all[0].descendants("c:errBars").is_empty());
    assert!(all[0].descendants("c15:datalabelsRange").is_empty());
    assert!(all[0].descendants("c:dLbl").is_empty());

    // Other labels alone leave them as they are, and null takes them out.
    let (p, _) = told(&base, r#""changes": [{"chart": 1, "labels": ["a", "b"]}]"#);
    let all = charts(&p);
    assert_eq!(values(&all[0], "c:plus"), [["0.5", "0.25"]]);
    assert_eq!(values(&all[0], "c15:dlblRangeCache"), [["low", "high"]]);
    for (change, says) in [
        (r#"{"values": [1, 2], "errors": [1]}"#, "one for each value"),
        (r#"{"values": [1, 2], "errors": [1, -1]}"#, "from zero on"),
        (
            r#"{"values": [1, 2], "x_errors": [1, 1]}"#,
            "stand at labels",
        ),
        (
            r#"{"values": [1, 2], "label_texts": ["a"]}"#,
            "one for each value",
        ),
    ] {
        let rest = format!(r#""changes": [{{"chart": 1, "series": [{change}, [1, 2]]}}]"#);
        refused(&base, &rest, says);
    }
    let (p, said) = told(
        &file(COLUMNS),
        r#""changes": [{"chart": 1, "series": [{"values": [1, 2], "errors": {"plus": [1, 2]}}, [1, 2]]}]"#,
    );
    assert_eq!(said, "");
    assert_eq!(values(&charts(&p)[0], "c:plus"), [["1", "2"]]);
}

#[test]
fn dots_and_columns_stand_in_one_chart() {
    let base = with(&file(COLUMNS), |name, text| {
        if !name.starts_with("word/charts/chart") {
            return text;
        }
        // The second series becomes one of dots on the same axes.
        let at = text.rfind("<c:ser>").unwrap();
        let end = text.rfind("</c:ser>").unwrap() + "</c:ser>".len();
        let dots = text[at..end]
            .replace("c:cat>", "c:xVal>")
            .replace("c:val>", "c:yVal>")
            .replace("<c:invertIfNegative val=\"0\"/>", "");
        let ids: String = text[end..]
            .match_indices("<c:axId val=\"")
            .take(2)
            .map(|(i, _)| {
                let rest = &text[end + i..];
                &rest[..rest.find("/>").unwrap() + 2]
            })
            .collect();
        format!(
            "{}{}",
            &text[..at],
            text[end..].replacen(
                "</c:barChart>",
                &format!("</c:barChart><c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>{dots}{ids}</c:scatterChart>"),
                1
            )
        )
    });
    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "labels": ["a", "b", "c"], "series": [
            [1, 2, 3], {"points": [[1, 5], [2.5, 6]]}]}]"#,
    );
    let all = charts(&p);
    assert_eq!(values(&all[0], "c:cat"), [["a", "b", "c"]]);
    assert_eq!(values(&all[0], "c:xVal"), [["1", "2.5"]]);
    assert_eq!(values(&all[0], "c:yVal"), [["5", "6"]]);
    refused(
        &base,
        r#""changes": [{"chart": 1, "series": [[1, 2], [3, 4]]}]"#,
        "two numbers for each dot",
    );
}

#[test]
fn charts_in_headers_and_notes_change() {
    let base = made(&format!(
        r#"{{"hieratic": 1, "page": {{"header": [{COLUMNS}]}}, "content": [["A", {{"type": "footnote", "content": [{}]}}, "."]]}}"#,
        COLUMNS.replace("Sales", "Noted")
    ));
    let found = hieratic::inspect(&base, &Limits::default()).unwrap();
    let places: Vec<(&str, bool)> = found["charts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["in"].as_str().unwrap(), c["chart"].is_number()))
        .collect();
    assert_eq!(places, [("header 1", true), ("footnotes", false)]);
    refused(
        &base,
        r#""changes": [{"chart": 1, "series": [[1, 2], [3, 4]]}]"#,
        "\"in\": \"header 1\"",
    );
    let p = edit(
        &base,
        r#""changes": [
            {"in": "header 1", "chart": 1, "series": [[8, 9], [3, 4]]},
            {"chart": "Noted", "title": "Changed"}]"#,
    );
    let chart = |part: &str| {
        let rels = p.xml(&format!("word/_rels/{part}.rels"));
        let id = p.xml(&format!("word/{part}")).descendants("c:chart")[0]
            .attr("r:id")
            .unwrap()
            .to_owned();
        let to = rels.elements().find(|r| r.attr("Id") == Some(&id)).unwrap();
        p.xml(&format!("word/{}", to.attr("Target").unwrap()))
    };
    assert_eq!(values(&chart("header1.xml"), "c:val")[0], ["8", "9"]);
    assert_eq!(title(&chart("footnotes.xml")), "Changed");
}

#[test]
fn bars_that_are_calculated_are_made_anew() {
    let base = file(
        r##"{"type": "chart", "kind": "waterfall", "title": "Year", "labels": ["Sales", "Cost", "Rest"],
            "colors": ["#112233"], "series": [{"values": [10, -4, null]}], "totals": ["Sales", "Rest"]}"##,
    );
    let found = hieratic::inspect(&base, &Limits::default()).unwrap();
    let one = &found["charts"][0];
    assert_eq!(one["kind"], "waterfall");
    assert_eq!(one["totals"], serde_json::json!(["Sales", "Rest"]));
    assert_eq!(one["series"][0]["values"], serde_json::json!([10, -4, 6]));

    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "labels": ["Sales", "Gift", "Cost", "Rest"],
            "series": [[10, 3, -5, 8]]}]"#,
    );
    let chart = &charts(&p)[0];
    assert_eq!(title(chart), "Year");
    let rows = values(chart, "c:val");
    let list = |n: usize| rows[n].clone();
    // Below the bars, what is added, what is taken away, and the sums.
    assert_eq!(list(0), ["0", "10", "8", "0"]);
    assert_eq!(list(1), ["0", "3", "0", "0"]);
    assert_eq!(list(5), ["10", "0", "0", "8"]);
    let mut xml = String::new();
    chart.write(&mut xml);
    assert!(xml.contains("112233"), "{xml}");
    assert_eq!(
        alts(&p),
        ["Year. Sales 10; Gift 3; Cost \u{2212}5; Rest 8."]
    );

    let funnel = file(
        r#"{"type": "chart", "kind": "funnel", "labels": ["a", "b"], "series": [{"values": [9, 4]}]}"#,
    );
    let p = edit(&funnel, r#""changes": [{"chart": 1, "series": [[8, 2]]}]"#);
    assert_eq!(values(&charts(&p)[0], "c:val")[1], ["8", "2"]);
    refused(
        &funnel,
        r#""changes": [{"chart": 1, "series": [[8, -2]]}]"#,
        "below zero",
    );
    let boxes = file(
        r#"{"type": "chart", "kind": "box_plot", "labels": ["a"], "series": [{"samples": [[1, 2, 3]]}]}"#,
    );
    refused(
        &boxes,
        r#""changes": [{"chart": 1, "labels": ["b"]}]"#,
        "does not keep the numbers",
    );
    let p = edit(
        &boxes,
        r#""changes": [{"chart": 1, "labels": ["b", "c"], "series": [{"samples": [[1, 2, 3], [4, 5]]}]}]"#,
    );
    assert_eq!(values(&charts(&p)[0], "c:cat")[0], ["b", "c"]);
}

/// The charts of the kinds Word has since 2016, in their order in the text.
fn newer(p: &Package) -> Vec<Element> {
    let rels = p.xml("word/_rels/document.xml.rels");
    p.xml("word/document.xml")
        .descendants("cx:chart")
        .iter()
        .map(|c| {
            let of = rels.elements().find(|r| r.attr("Id") == c.attr("r:id"));
            let target = of.and_then(|r| r.attr("Target")).unwrap();
            p.xml(&format!("word/{}", target.trim_start_matches("/word/")))
        })
        .collect()
}

/// A file with a chart of one of these kinds, as Word writes them.
fn word_chart(labels: &[&str], series: &[(&str, &[f64])], plot: &str) -> Vec<u8> {
    let base = file(
        r#"{"type": "chart", "kind": "treemap", "alt": "x", "tree": [{"name": "a", "value": 1}]}"#,
    );
    let pts = |list: &mut dyn Iterator<Item = String>| -> String {
        list.enumerate()
            .map(|(i, v)| format!("<cx:pt idx=\"{i}\">{v}</cx:pt>"))
            .collect()
    };
    let mut data = String::new();
    for (n, (_, values)) in series.iter().enumerate() {
        data.push_str(&format!("<cx:data id=\"{n}\">"));
        if !labels.is_empty() {
            data.push_str(&format!(
                "<cx:strDim type=\"cat\"><cx:f>Sheet1!$A$2:$A$9</cx:f><cx:lvl ptCount=\"{}\">{}</cx:lvl></cx:strDim>",
                labels.len(),
                pts(&mut labels.iter().map(|l| (*l).to_owned()))
            ));
        }
        data.push_str(&format!(
            "<cx:numDim type=\"val\"><cx:f>Sheet1!$B$2:$B$9</cx:f><cx:lvl ptCount=\"{}\" formatCode=\"General\">{}</cx:lvl></cx:numDim></cx:data>",
            values.len(),
            pts(&mut values.iter().map(f64::to_string))
        ));
    }
    with(&base, |name, text| {
        if name != "word/charts/chartEx1.xml" {
            return text;
        }
        let book = &text[text.find("<cx:externalData").unwrap()..];
        let book = &book[..book.find("<cx:data ").unwrap()];
        format!(
            "<cx:chartSpace xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:cx=\"http://schemas.microsoft.com/office/drawing/2014/chartex\"><cx:chartData>{book}{data}</cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion>{plot}</cx:plotAreaRegion><cx:axis id=\"0\"><cx:catScaling/></cx:axis><cx:axis id=\"1\"><cx:valScaling min=\"0\" max=\"25\"/></cx:axis></cx:plotArea></cx:chart></cx:chartSpace>"
        )
    })
}

fn waterfall_of_word() -> Vec<u8> {
    word_chart(
        &["Start", "Sales", "Cost", "End"],
        &[("M", &[20.0, 4.0, -14.0, 10.0])],
        r#"<cx:series layoutId="waterfall" uniqueId="{7E1798A4-F77B-4EDD-98BD-7520ED730B00}"><cx:tx><cx:txData><cx:f>Sheet1!$B$1</cx:f><cx:v>M</cx:v></cx:txData></cx:tx><cx:dataPt idx="2"><cx:spPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></cx:spPr></cx:dataPt><cx:dataLabels pos="outEnd"><cx:visibility seriesName="0" categoryName="0" value="1"/></cx:dataLabels><cx:dataId val="0"/><cx:layoutPr><cx:subtotals><cx:idx val="0"/><cx:idx val="3"/></cx:subtotals></cx:layoutPr></cx:series>"#,
    )
}

fn texts_of(chart: &Element, name: &str) -> Vec<String> {
    chart.descendants(name).iter().map(|e| e.text()).collect()
}

fn places(chart: &Element, name: &str, key: &str) -> Vec<String> {
    let all = chart.descendants(name);
    all.iter()
        .filter_map(|e| e.attr(key).map(str::to_owned))
        .collect()
}

#[test]
fn a_waterfall_of_word_takes_other_numbers() {
    let base = waterfall_of_word();
    let found = hieratic::inspect(&base, &Limits::default()).unwrap();
    let one = &found["charts"][0];
    assert_eq!(one["kind"], "waterfall");
    assert_eq!(one["totals"], serde_json::json!(["Start", "End"]));

    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "title": "New", "labels": ["Start", "Sales", "Gift", "Cost", "End"],
            "series": [{"name": "Mio", "values": [20, 4, 3, -14, 13]}]}]"#,
    );
    let chart = &newer(&p)[0];
    assert_eq!(
        texts_of(chart, "cx:pt"),
        [
            "Start", "Sales", "Gift", "Cost", "End", "20", "4", "3", "-14", "13"
        ]
    );
    // The sums and the colour go with their labels.
    assert_eq!(places(chart, "cx:idx", "val"), ["0", "4"]);
    assert_eq!(places(chart, "cx:dataPt", "idx"), ["3"]);
    assert_eq!(texts_of(chart, "cx:v"), ["Mio"]);
    assert_eq!(texts_of(chart, "a:t"), ["New"]);
    // It goes up to 27 now.
    assert_eq!(places(chart, "cx:valScaling", "max"), ["auto"]);
    assert_eq!(places(chart, "cx:valScaling", "min"), ["0"]);
    // Programs that do not know the kind show a chart of bars.
    let text = p.xml("word/document.xml");
    let other = &text.descendants("mc:Fallback")[0];
    assert_eq!(other.descendants("c:chart").len(), 1);
    assert_eq!(values(&charts(&p)[0], "c:cat")[0].len(), 5);
    // Nothing of the old one is left.
    let count = |tail: &str| p.parts.keys().filter(|n| n.ends_with(tail)).count();
    assert_eq!(count(".xlsx"), 2);
    let all = p.parts.keys().filter(|n| n.contains("/chartEx"));
    assert_eq!(all.count(), 2);

    let p = edit(&base, r#""changes": [{"chart": 1, "totals": ["End"]}]"#);
    assert_eq!(places(&newer(&p)[0], "cx:idx", "val"), ["3"]);
    for (change, says) in [
        (r#""totals": ["Ende"]"#, "none of the labels"),
        (r#""series": [[1, 2]]"#, "4 labels and 2 values"),
        (
            r#""series": [[1, 2, 3, 4], [1, 2, 3, 4]]"#,
            "shows 1 series",
        ),
        (r#""series": [{"points": [[1, 2]]}]"#, "takes only numbers"),
        (r#""series": [{"samples": [[1, 2]]}]"#, "no \"samples\""),
        (r#""tree": [{"name": "a", "value": 1}]"#, "has no \"tree\""),
        (r#""tree": [{"name": "a", "value": 0}]"#, "above zero"),
    ] {
        refused(
            &base,
            &format!(r#""changes": [{{"chart": 1, {change}}}]"#),
            says,
        );
    }
}

#[test]
fn boxes_of_word_take_samples() {
    let base = word_chart(
        &["p", "p", "q", "q"],
        &[("M", &[1.0, 2.0, 5.0, 6.0])],
        r#"<cx:series layoutId="boxWhisker" uniqueId="{7E1798A4-F77B-4EDD-98BD-7520ED730B00}"><cx:dataId val="0"/><cx:layoutPr><cx:statistics quartileMethod="exclusive"/></cx:layoutPr></cx:series>"#,
    );
    let found = hieratic::inspect(&base, &Limits::default()).unwrap();
    let one = &found["charts"][0];
    assert_eq!(one["labels"], serde_json::json!(["p", "q"]));
    assert_eq!(
        one["series"][0]["samples"],
        serde_json::json!([[1, 2], [5, 6]])
    );
    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "labels": ["p", "r"], "series": [
            {"name": "A", "samples": [[1, 2, 3], [4]]}, {"name": "B", "samples": [[7], [8, 9]]}]}]"#,
    );
    let chart = &newer(&p)[0];
    assert_eq!(chart.descendants("cx:data").len(), 2);
    assert_eq!(chart.descendants("cx:series").len(), 2);
    assert_eq!(places(chart, "cx:dataId", "val"), ["0", "1"]);
    let names: Vec<String> = texts_of(chart.descendants("cx:strDim")[0], "cx:pt");
    assert_eq!(names, ["p", "p", "p", "r", "r"]);
    let second = chart.descendants("cx:numDim")[1].clone();
    assert_eq!(places(&second, "cx:pt", "idx"), ["0", "3", "4"]);
    let ids = places(chart, "cx:series", "uniqueId");
    assert_ne!(ids[0], ids[1]);
    refused(
        &base,
        r#""changes": [{"chart": 1, "series": [[1, 2, 3, 4]]}]"#,
        "write {\"samples\"",
    );
}

#[test]
fn a_map_keeps_to_its_numbers() {
    let base = word_chart(
        &["Spain", "France"],
        &[("M", &[1.0, 2.0])],
        r#"<cx:series layoutId="regionMap" uniqueId="{7E1798A4-F77B-4EDD-98BD-7520ED730B00}"><cx:dataId val="0"/></cx:series>"#,
    );
    let (p, said) = told(&base, r#""changes": [{"chart": 1, "series": [[3, 4]]}]"#);
    assert_eq!(said, "");
    assert_eq!(
        texts_of(&newer(&p)[0], "cx:pt"),
        ["Spain", "France", "3", "4"]
    );
    let (_, said) = told(
        &base,
        r#""changes": [{"chart": 1, "labels": ["Spain", "Italy"], "series": [[3, 4]]}]"#,
    );
    assert!(said.contains("on the web"), "{said}");
}

#[test]
fn parts_that_stay_keep_their_colour() {
    let base = file(
        r##"{"type": "chart", "kind": "treemap", "title": "Sales", "tree": [
            {"name": "Europe", "children": [{"name": "Spain", "value": 6}, {"name": "France", "value": 14}]},
            {"name": "Asia", "value": 24, "color": "#123456"}]}"##,
    );
    let colors = |p: &Package| -> std::collections::BTreeMap<String, String> {
        let chart = &newer(p)[0];
        let point = chart.descendants("cx:dataPt");
        let text = |e: &Element| {
            let mut out = String::new();
            e.child("cx:spPr")
                .and_then(|s| s.child("a:solidFill"))
                .unwrap()
                .write(&mut out);
            out
        };
        let names = chart.descendants("cx:strDim");
        let levels = names[0].descendants("cx:lvl");
        assert_eq!(levels.len(), 2);
        point
            .iter()
            .map(|e| (e.attr("idx").unwrap().to_owned(), text(e)))
            .collect()
    };
    let old = colors(&opened(&base));
    // Asia, Europe, France, Spain.
    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "tree": [
            {"name": "Europe", "children": [{"name": "Spain", "value": 36}, {"name": "Italy", "value": 4}]},
            {"name": "Asia", "value": 24}, {"name": "Africa", "value": 13}]}]"#,
    );
    // Europe, Spain, Italy, Asia, Africa.
    let new = colors(&p);
    assert_eq!(new["0"], old["1"]);
    assert_eq!(new["1"], old["3"]);
    assert_eq!(new["2"], old["3"]);
    assert_eq!(new["3"], old["0"]);
    assert!(old.values().all(|c| *c != new["4"]), "{new:?}");
    assert_eq!(
        alts(&p)[0],
        "Sales. Europe 40 (Spain 36; Italy 4); Asia 24; Africa 13."
    );
    let text = p.xml("word/document.xml");
    let drawn = texts_of(text.descendants("mc:Fallback")[0], "w:t").concat();
    assert!(
        drawn.contains("Africa") && !drawn.contains("France"),
        "{drawn}"
    );
    refused(
        &base,
        r#""changes": [{"chart": 1, "labels": ["a"]}]"#,
        "has no \"labels\"",
    );
}

#[test]
fn placeholders_in_the_newer_charts_are_filled() {
    let base = with(&waterfall_of_word(), |name, text| {
        match name == "word/charts/chartEx1.xml" {
            true => text
                .replace(">Sales<", ">{{ what }}<")
                .replace(">4<", ">{{ n }}<"),
            false => text,
        }
    });
    let data = r#"{"what": "Gifts", "n": 7}"#;
    let file = try_edit(&base, r#""changes": [{"fill": true}]"#, Some(data)).unwrap();
    let p = opened(&file);
    let texts = texts_of(&newer(&p)[0], "cx:pt");
    assert_eq!(texts[1], "Gifts");
    assert_eq!(texts[5], "7");
    assert_eq!(values(&charts(&p)[0], "c:cat")[0][1], "Gifts");
    let e = try_edit(
        &base,
        r#""changes": [{"fill": true}]"#,
        Some(r#"{"what": "Gifts", "n": "much"}"#),
    );
    assert!(e.unwrap_err().join("\n").contains("stands for a number"));
}

#[test]
fn an_axis_that_ends_too_soon_is_opened() {
    let base = file(&COLUMNS.replace(
        "\"labels\"",
        r#""value_axis": {"min": 0, "max": 5, "step": 1}, "labels""#,
    ));
    let ends = |p: &Package| {
        let chart = charts(p).remove(0);
        (
            chart.descendants("c:max").len(),
            chart.descendants("c:min").len(),
            chart.descendants("c:majorUnit").len(),
        )
    };
    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "series": [[1, 5], [2, 2]]}]"#,
    );
    assert_eq!(ends(&p), (1, 1, 1));
    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "series": [[1, 50], [2, 2]]}]"#,
    );
    assert_eq!(ends(&p), (0, 1, 0));
}

#[test]
fn days_are_given_as_dates() {
    let base = with(&file(COLUMNS), |name, text| {
        if !name.starts_with("word/charts/chart") {
            return text;
        }
        let mut text = text.replace("c:catAx>", "c:dateAx>");
        while let Some(i) = text.find("<c:cat><c:strRef>") {
            let end = i + text[i..].find("</c:cat>").unwrap();
            text.replace_range(
                i..end,
                r#"<c:cat ><c:numRef><c:f>Sheet1!$A$2:$A$3</c:f><c:numCache><c:formatCode>d/m/yy</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>46023</c:v></c:pt><c:pt idx="1"><c:v>46054</c:v></c:pt></c:numCache></c:numRef>"#,
            );
        }
        text
    });
    let shown = hieratic::inspect(&base, &Limits::default()).unwrap();
    assert_eq!(
        shown["charts"][0]["labels"],
        serde_json::json!(["2026-01-01", "2026-02-01"])
    );
    let p = edit(
        &base,
        r#""changes": [{"chart": 1, "labels": ["2027-01-01", "2027-01-02"]}]"#,
    );
    assert_eq!(values(&charts(&p)[0], "c:cat")[0], ["46388", "46389"]);
    refused(
        &base,
        r#""changes": [{"chart": 1, "labels": ["May", "June"]}]"#,
        "has days as labels",
    );
}

#[test]
fn inspect_lists_charts_that_can_be_given_back() {
    let base = file(COLUMNS);
    let shown = hieratic::inspect(&base, &Limits::default()).unwrap();
    let chart = &shown["charts"][0];
    assert_eq!(chart["chart"], 1);
    assert_eq!(chart["block"], 2);
    assert_eq!(chart["kind"], "column");
    assert_eq!(chart["title"], "Sales");
    let change =
        serde_json::json!({"chart": 1, "labels": chart["labels"], "series": chart["series"]});
    let p = edit(&base, &format!(r#""changes": [{change}]"#));
    let before = charts(&Package::open(&base)).remove(0);
    for part in ["c:val", "c:cat", "c:tx"] {
        assert_eq!(values(&charts(&p)[0], part), values(&before, part));
    }
}

const FILL: &str = r#""changes": [{"fill": true}]"#;

/// A file whose chart has placeholders, as Word may cut them up.
fn form() -> Vec<u8> {
    with(&file(COLUMNS), |name, text| {
        if !name.starts_with("word/charts/chart") {
            return text;
        }
        text.replace(
            "<a:t>Sales</a:t>",
            "<a:t>Sales {{ ye</a:t></a:r><a:r><a:t>ar }}</a:t>",
        )
        .replace("<c:v>North</c:v>", "<c:v>{{ region }}</c:v>")
    })
}

#[test]
fn placeholders_in_a_chart_are_filled() {
    let form = form();
    let shown = hieratic::inspect(&form, &Limits::default()).unwrap();
    assert_eq!(
        shown["placeholders"],
        serde_json::json!(["{{ year }}", "{{ region }}"])
    );
    let data = r#"{"year": 2027, "region": "A & B"}"#;
    let p = opened(&try_edit(&form, FILL, Some(data)).unwrap());
    let chart = charts(&p).remove(0);
    assert_eq!(title(&chart), "Sales 2027");
    assert_eq!(values(&chart, "c:tx").last().unwrap(), &["South"]);
    assert!(values(&chart, "c:tx").contains(&vec!["A & B".to_owned()]));
    let book = p
        .parts
        .iter()
        .find(|(n, _)| n.ends_with(".xlsx"))
        .unwrap()
        .1
        .clone();
    let sheet = Package::open(&book).xml("xl/worksheets/sheet1.xml");
    assert_eq!(sheet.descendants("c")[0].text(), "A & B");
    // A name the data does not have is told with its place.
    let e = try_edit(&form, FILL, Some(r#"{"year": 1}"#))
        .unwrap_err()
        .join("\n");
    assert!(e.contains("region") && e.contains("in a chart"), "{e}");
    let odd = with(&form, |_, text| text.replace("{{ region }}", "{{#each x}}"));
    let e = try_edit(&odd, FILL, Some(data)).unwrap_err().join("\n");
    assert!(e.contains("holds values only"), "{e}");
}

#[test]
fn placeholders_in_a_diagram_are_filled() {
    const DATA: &str = r#"<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:ptLst><dgm:pt modelId="1"><dgm:t><a:bodyPr/><a:p><a:r><a:t>First {{ na</a:t></a:r><a:r><a:t>me }}!</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst></dgm:dataModel>"#;
    let base = file("\"x\"");
    let limits = ZipLimits {
        max_entries: 1000,
        max_entry_bytes: 1 << 24,
        max_total_bytes: 1 << 26,
    };
    let mut zip = ZipWriter::new();
    for entry in read(&base, limits).unwrap() {
        let mut data = entry.data;
        if entry.name == "[Content_Types].xml" {
            let text = String::from_utf8(data).unwrap();
            data = text.replace("</Types>", r#"<Override PartName="/word/diagrams/data1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml"/></Types>"#).into_bytes();
        } else if entry.name == "word/_rels/document.xml.rels" {
            let text = String::from_utf8(data).unwrap();
            data = text.replace("</Relationships>", r#"<Relationship Id="rId90" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="diagrams/data1.xml"/></Relationships>"#).into_bytes();
        }
        zip.add(&entry.name, &data).unwrap();
    }
    zip.add("word/diagrams/data1.xml", DATA.as_bytes()).unwrap();
    let form = zip.finish().unwrap();
    let p = opened(&try_edit(&form, FILL, Some(r#"{"name": "step"}"#)).unwrap());
    let texts: String = p
        .xml("word/diagrams/data1.xml")
        .descendants("a:t")
        .iter()
        .map(|t| t.text())
        .collect();
    assert_eq!(texts, "First step!");
}
