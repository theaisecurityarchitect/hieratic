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
    for (old, new, says) in [
        (
            "<c:chart>",
            "<c:pivotSource><c:name>x</c:name></c:pivotSource><c:chart>",
            "pivot",
        ),
        (
            "<c:barChart>",
            "<c:errBars><c:plus/></c:errBars><c:barChart>",
            "error bars",
        ),
        (
            "<c:strCache><c:ptCount val=\"2\"/>",
            "<c:strCache><c:ptCount val=\"2000000000\"/>",
            "more than can be read",
        ),
    ] {
        let odd = with(&base, |name, text| {
            match name.starts_with("word/charts/chart") {
                true => text.replace(old, new),
                false => text,
            }
        });
        refused(
            &odd,
            r#""changes": [{"chart": 1, "series": [[1, 2], [3, 4]]}]"#,
            says,
        );
    }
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
