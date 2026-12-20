//! The findings of the eleventh review: new content in a file, table and
//! list styles.

mod common;

use common::{Package, problems, render, text_of};
use hieratic::xml::Element;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

fn made(content: &str) -> Vec<u8> {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn in_part(archive: &[u8], part: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    for entry in read(archive, ZipLimits::default()).unwrap() {
        let data = if entry.name == part {
            let text = String::from_utf8(entry.data).unwrap();
            let new = change(&text);
            assert_ne!(new, text, "{part} was not changed");
            new.into_bytes()
        } else {
            entry.data
        };
        zip.add(&entry.name, &data).unwrap();
    }
    zip.finish().unwrap()
}

/// A file whose body is this, with the last section behind it.
fn body(inner: &str) -> Vec<u8> {
    in_part(&made(r#""x""#), "word/document.xml", |t| {
        let start = t.find("<w:body>").unwrap() + "<w:body>".len();
        let end = t.rfind("<w:sectPr").unwrap();
        format!("{}{inner}{}", &t[..start], &t[end..])
    })
}

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn control(props: &str, inner: &str) -> String {
    format!("<w:sdt><w:sdtPr>{props}</w:sdtPr><w:sdtContent>{inner}</w:sdtContent></w:sdt>")
}

fn try_edit(file: Vec<u8>, changes: &str) -> Result<Package, Vec<String>> {
    let mut files = Files::new();
    files.insert("f.docx", file);
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", "changes": [{changes}]}}"#);
    hieratic::render(json.as_bytes(), &options)
        .map(|bytes| Package::open(&bytes))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

#[track_caller]
fn edit(file: Vec<u8>, changes: &str) -> Package {
    let p = try_edit(file, changes).unwrap_or_else(|e| panic!("{e:?}"));
    p.assert_sound();
    p
}

#[track_caller]
fn refused(file: Vec<u8>, changes: &str, piece: &str) {
    let found = try_edit(file, changes).err().unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

/// The shape of the text: the text of paragraphs, "#" for tables, and
/// controls in brackets.
fn shape(p: &Package) -> String {
    fn walk(e: &Element, out: &mut Vec<String>) {
        for e in e.elements() {
            match e.name.as_str() {
                "w:p" => out.push(text_of(e)),
                "w:tbl" => out.push("#".into()),
                "w:sdt" => {
                    out.push("(".into());
                    walk(e.child("w:sdtContent").unwrap(), out);
                    out.push(")".into());
                }
                "w:sectPr" => out.push("S".into()),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(p.document().child("w:body").unwrap(), &mut out);
    out.join("|")
}

const TABLE: &str = r#"{"type": "table", "rows": [["t"]]}"#;

/// The codes of the fields of a part, and whether Word works them out
/// again.
fn fields(root: &Element) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:fldChar" if e.attr("w:fldCharType") == Some("begin") => {
                out.push((String::new(), e.attr("w:dirty") == Some("true")));
            }
            "w:instrText" => out.last_mut().unwrap().0.push_str(e.text().trim()),
            _ => {}
        }
        let kids: Vec<_> = e.elements().collect();
        stack.extend(kids.into_iter().rev());
    }
    out
}

// 1
#[test]
fn white_space_behind_the_last_section_hides_nothing() {
    let file = in_part(&body(&p("a")), "word/document.xml", |t| {
        t.replace("</w:sectPr></w:body>", "</w:sectPr>\n  </w:body>")
    });
    let done = edit(file.clone(), &format!(r#"{{"content": [{TABLE}]}}"#));
    assert_eq!(shape(&done), "a|#||S");
    let done = edit(file, r#"{"add": ["b"]}"#);
    assert_eq!(shape(&done), "a|b|S");
}

// 2
#[test]
fn the_controls_around_a_place_are_asked() {
    let lock = r#"<w:lock w:val="sdtContentLocked"/>"#;
    let bound = r#"<w:dataBinding w:xpath="/a" w:storeItemID="{1}"/>"#;
    for (props, piece) in [
        (lock, "locked against changes"),
        (bound, "stored elsewhere"),
    ] {
        let file = body(&[p("one"), control(props, &p("in")), p("end")].concat());
        for change in [
            r#"{"block": 2, "content": ["n"]}"#,
            r#"{"block": 2, "remove": true}"#,
        ] {
            refused(file.clone(), change, piece);
        }
        // A new text is stored as well, or the control goes on without
        // the store.
        let text = r#"{"block": 2, "text": "n"}"#;
        if props == lock {
            refused(file.clone(), text, piece);
        } else {
            let done = edit(file.clone(), text);
            assert!(done.document().descendants("w:dataBinding").is_empty());
        }
        // Behind its last paragraph there is room behind the control.
        let done = edit(file, &format!(r#"{{"after": 2, "content": [{TABLE}]}}"#));
        assert_eq!(shape(&done), "one|(|in|)|#||end|S");
    }
    for props in [
        "<w:text/>",
        "<w:date/>",
        "<w:picture/>",
        "<w:dropDownList/>",
    ] {
        let file = body(&[p("one"), control(props, &p("in")), p("end")].concat());
        let done = edit(file, &format!(r#"{{"after": 2, "content": [{TABLE}]}}"#));
        assert_eq!(shape(&done), "one|(|in|)|#||end|S");
    }
    // One inside another.
    let inner = control(r#"<w:tag w:val="inn"/>"#, &p("in"));
    let file = body(
        &[
            control(&format!(r#"<w:tag w:val="out"/>{lock}"#), &inner),
            p("end"),
        ]
        .concat(),
    );
    refused(file, r#"{"control": "inn", "content": ["n"]}"#, "locked");
    let inner = control(lock, &p("in"));
    let file = body(&[control(r#"<w:tag w:val="out"/>"#, &inner), p("end")].concat());
    refused(file, r#"{"control": "out", "content": ["n"]}"#, "locked");
    // What is put in is no prompt any more.
    let file = body(&[control("<w:showingPlcHdr/>", &p("click")), p("end")].concat());
    let done = edit(file, r#"{"block": 1, "content": ["real"]}"#);
    assert!(done.document().descendants("w:showingPlcHdr").is_empty());
    assert_eq!(shape(&done), "(|real|)|end|S");
}

// 3
#[test]
fn many_charts_are_taken_over_in_time() {
    let chart = r#"{"type": "chart", "kind": "column", "categories": ["a"], "series": [{"name": "S", "values": [1]}]}"#;
    let many = vec![chart; 1000].join(",");
    let start = Instant::now();
    let done = try_edit(made(r#""a""#), &format!(r#"{{"content": [{many}]}}"#)).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
    let charts = done
        .parts
        .keys()
        .filter(|n| n.starts_with("word/charts/chart"));
    assert_eq!(charts.count(), 1000);
}

// 4
#[test]
fn nothing_new_keeps_tables_apart() {
    let cell = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/></w:tblGrid><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>";
    let marked = r#"<w:p><w:bookmarkStart w:id="7" w:name="b"/><w:r><w:t>x</w:t></w:r><w:bookmarkEnd w:id="7"/></w:p>"#;
    let file = body(&[cell, marked, cell, &p("end")].concat());
    for change in [
        r#"{"block": 2, "content": []}"#,
        r#"{"bookmark": "b", "content": []}"#,
    ] {
        assert_eq!(shape(&edit(file.clone(), change)), "#||#|end|S");
        assert_eq!(
            shape(&edit(body(marked), change.replace('2', "1").as_str())),
            "|S"
        );
    }
}

// 5
#[test]
fn a_sequence_counted_by_chapter_is_counted_on() {
    let caption = |seq: &str, n: u32| {
        format!(
            r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> {seq} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{n}</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
        )
    };
    let file = body(
        &[
            caption(r"SEQ Figure \* ARABIC \s 1", 1),
            caption(r"SEQ Table \* ARABIC", 1),
            caption(r"SEQ Table \* ARABIC", 2),
        ]
        .concat(),
    );
    let figure = |kind: &str| {
        format!(r#"{{"type": "figure", "kind": "{kind}", "caption": "c", "content": {TABLE}}}"#)
    };
    let done = edit(
        file,
        &format!(
            r#"{{"after": 0, "content": [{}, {}]}}"#,
            figure("table"),
            figure("figure")
        ),
    );
    assert_eq!(shape(&done), "Table 1: c|#||#|Figure 1: c|2|2|3|S");
    let odd: Vec<bool> = fields(&done.document())
        .into_iter()
        .filter(|(code, _)| code.starts_with("SEQ Figure"))
        .map(|(_, dirty)| dirty)
        .collect();
    assert_eq!(odd, [false, false]);
}

// 6
#[test]
fn what_shows_a_moved_number_is_worked_out_again() {
    let file = made(
        r#"{"type": "heading", "text": "H", "label": "h"},
           {"type": "figure", "kind": "table", "label": "t", "caption": "c", "content": {"type": "table", "rows": [["t"]]}},
           ["a", {"type": "footnote", "content": [["see ", {"type": "ref", "to": "t"}]]}, "b"]"#,
    );
    let field = |code: &str| {
        format!(
            r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> {code} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
        )
    };
    // As Word leaves them.
    let clean = |t: &str| t.replace(r#" w:dirty="true""#, "");
    let file = in_part(&file, "word/document.xml", |t| {
        let at = t.rfind("<w:sectPr").unwrap();
        let more = [
            field(r"REF h \n \h"),
            field(r"REF h \h"),
            field("PAGEREF h"),
            field("NOTEREF h"),
            field("PAGE"),
        ];
        clean(&format!("{}{}{}", &t[..at], more.concat(), &t[at..]))
    });
    let notes = |p: &Package| {
        fields(&p.xml("word/footnotes.xml"))
            .into_iter()
            .map(|(_, d)| d)
            .collect::<Vec<_>>()
    };
    let text = |p: &Package| {
        let all = fields(&p.document());
        all[all.len() - 5..]
            .iter()
            .map(|(_, d)| *d)
            .collect::<Vec<_>>()
    };
    let done = edit(
        file.clone(),
        r#"{"after": 0, "content": [{"type": "heading", "text": "N"}]}"#,
    );
    assert_eq!(text(&done), [true, false, true, true, false]);
    let figure = format!(
        r#"{{"after": 0, "content": [{{"type": "figure", "kind": "table", "caption": "n", "content": {TABLE}}}]}}"#
    );
    let done = edit(file.clone(), &figure);
    assert_eq!(text(&done), [true, true, true, true, false]);
    assert_eq!(notes(&done), [true]);
    // A new text moves nothing.
    let done = edit(file, r#"{"replace": {"H": "I"}}"#);
    assert_eq!(text(&done), [false; 5]);
}

// 7
#[test]
fn a_part_is_declared_once() {
    for part in [
        "/word/footnotes.xml",
        "/Word/FootNotes.xml",
        "/word/charts/chart1.xml",
    ] {
        let file = in_part(&made(r#""a""#), "[Content_Types].xml", |t| {
            t.replace(
                "</Types>",
                &format!(r#"<Override PartName="{part}" ContentType="application/xml"/></Types>"#),
            )
        });
        let done = try_edit(
            file,
            r#"{"content": [["n", {"type": "footnote", "content": "f"}], {"type": "chart", "kind": "pie", "categories": ["a"], "series": [{"name": "S", "values": [1]}]}]}"#,
        )
        .unwrap();
        let mut names: Vec<String> = done
            .xml("[Content_Types].xml")
            .elements()
            .filter_map(|e| e.attr("PartName").map(str::to_lowercase))
            .collect();
        names.sort();
        let all = names.len();
        names.dedup();
        assert_eq!(names.len(), all);
    }
}

// 8
#[test]
fn a_table_shows_the_parts_of_the_style_it_builds_on() {
    let p = render(
        r##"{"hieratic": 1, "styles": {
          "table": {"table": {"last_row": {"bold": true}, "even_columns": {"fill": "#eeeeee"}}},
          "own": {"kind": "table", "table": {"fill": "#ffffff"}}},
        "content": [{"type": "table", "rows": [["a"]]},
                    {"type": "table", "style": "table", "rows": [["a"]]},
                    {"type": "table", "style": "own", "rows": [["a"]]}]}"##,
    );
    let document = p.document();
    for look in document.descendants("w:tblLook") {
        assert_eq!(look.attr("w:lastRow"), Some("1"));
        assert_eq!(look.attr("w:noVBand"), Some("0"));
    }
}

/// The entries of all lists with the number Word shows, counted as Word
/// counts: lists of one definition share their numbers, and a list that
/// says where a level starts sets it when it uses the level first.
fn numbered(p: &Package) -> Vec<String> {
    use std::collections::{BTreeMap, BTreeSet};
    let lists = p.xml("word/numbering.xml");
    let shapes: BTreeMap<&str, &Element> = lists
        .elements()
        .filter_map(|e| Some((e.attr("w:abstractNumId")?, e)))
        .collect();
    let nums: BTreeMap<&str, &Element> = lists
        .elements()
        .filter_map(|e| Some((e.attr("w:numId")?, e)))
        .collect();
    let val = |e: &Element, name: &str| {
        e.child(name)
            .and_then(|c| c.attr("w:val"))
            .map(str::to_owned)
    };
    let mut counts: BTreeMap<String, [Option<u32>; 9]> = BTreeMap::new();
    let mut used: BTreeSet<(String, usize)> = BTreeSet::new();
    let mut out = Vec::new();
    let document = p.document();
    for par in document.descendants("w:p") {
        let Some(at) = par.child("w:pPr").and_then(|p| p.child("w:numPr")) else {
            continue;
        };
        let (id, depth) = (val(at, "w:numId").unwrap(), val(at, "w:ilvl").unwrap());
        let depth: usize = depth.parse().unwrap();
        let num = nums[id.as_str()];
        let shape = val(num, "w:abstractNumId").unwrap();
        let over = |l: usize| {
            num.elements()
                .find(|e| e.name == "w:lvlOverride" && e.attr("w:ilvl") == Some(&l.to_string()))
        };
        let level = |l: usize| -> &Element {
            over(l).and_then(|o| o.child("w:lvl")).unwrap_or_else(|| {
                shapes[shape.as_str()]
                    .elements()
                    .find(|e| e.name == "w:lvl" && e.attr("w:ilvl") == Some(&l.to_string()))
                    .unwrap()
            })
        };
        let count = counts.entry(shape.clone()).or_default();
        let first = used.insert((id.clone(), depth));
        let anew = over(depth)
            .and_then(|o| val(o, "w:startOverride"))
            .filter(|_| first);
        count[depth] = Some(match (anew, count[depth]) {
            (Some(n), _) => n.parse().unwrap(),
            (None, Some(n)) => n + 1,
            (None, None) => val(level(depth), "w:start").unwrap().parse().unwrap(),
        });
        count[depth + 1..].fill(None);
        let mut mark = val(level(depth), "w:lvlText").unwrap();
        for (l, n) in count.iter().enumerate() {
            let n = n.unwrap_or(1);
            let shown = match val(level(l), "w:numFmt").as_deref() {
                Some("lowerLetter") => char::from(b'a' + n as u8 - 1).to_string(),
                _ => n.to_string(),
            };
            mark = mark.replace(&format!("%{}", l + 1), &shown);
        }
        out.push(mark);
    }
    out
}

// 9 and 13, and what came to light beside them. Seen in Word as well.
#[test]
fn a_list_inside_counts_for_itself() {
    let styles = r#""styles": {"l": {"kind": "list", "levels": [{"numbering": "1.", "start": 2}, {"numbering": "1.1", "full": true}, {"numbering": "a)"}]}}"#;
    let marks = |content: &str| {
        numbered(&render(&format!(
            r#"{{"hieratic": 1, {styles}, "content": [{content}]}}"#
        )))
    };
    let of = |start: &str| format!(r#"{{"type": "enum", {start} "items": ["x", "y"]}}"#);
    let (plain, five, one) = (of(""), of(r#""start": 5,"#), of(r#""start": 1,"#));
    assert_eq!(
        marks(&format!(
            r#"{{"type": "enum", "style": "l", "items": [["A", {plain}], ["B", {five}], ["C", {plain}, "and", {plain}], "D"]}}"#
        )),
        [
            "2.", "2.1", "2.2", "3.", "3.5", "3.6", "4.", "4.1", "4.2", "4.1", "4.2", "5."
        ]
    );
    // Where the style begins does not hold against the list.
    assert_eq!(
        marks(&one.replace("\"start\"", "\"style\": \"l\", \"start\"")),
        ["1.", "2."]
    );
    // Without a style, also if the lists look different.
    let full = |n: &str, more: &str| {
        format!(
            r#"{{"type": "enum", "numbering": "{n}", "full": true, {more} "items": ["x", "y"]}}"#
        )
    };
    assert_eq!(
        marks(&format!(
            r#"{{"type": "enum", "items": [["A", {}], ["B", {}], ["C", {}, {}], "D"]}}"#,
            full("1.1", ""),
            full("1.1", r#""start": 5,"#),
            full("1.a", ""),
            full("1.1", "")
        )),
        [
            "1.", "1.1", "1.2", "2.", "2.5", "2.6", "3.", "3.a", "3.b", "3.1", "3.2", "4."
        ]
    );
}

#[test]
fn what_a_list_style_says_is_not_said_again() {
    let json = |list: &str| {
        format!(
            r#"{{"hieratic": 1, "styles": {{"l": {{"kind": "list", "levels": [{{"marker": "+"}}]}}}},
                "content": [{{"style": "l", "items": ["x"], {list}}}]}}"#
        )
    };
    for (list, count) in [
        (r#""type": "list", "marker": "-""#, 1),
        (
            r#""type": "enum", "numbering": "a)", "full": true, "indent": "5mm", "body_indent": "5mm""#,
            4,
        ),
        (r#""type": "list", "tight": false, "size": 9"#, 0),
        (r#""type": "enum", "start": 3"#, 0),
    ] {
        let found = problems(&json(list));
        assert_eq!(found.len(), count, "{found:?}");
        assert!(
            found.iter().all(|f| f.contains("the list style gives")),
            "{found:?}"
        );
    }
}

// 12
#[test]
fn stripes_are_as_wide_as_the_style_below_says() {
    let p = render(
        r##"{"hieratic": 1, "styles": {
          "a": {"kind": "table", "table": {"stripe": 3, "even": {"fill": "#ff0000"}}},
          "b": {"extends": "a", "kind": "table", "table": {"even": {"fill": "#00ff00"}}},
          "c": {"extends": "a", "kind": "table", "table": {"stripe": 1}},
          "d": {"kind": "table", "table": {"odd": {"fill": "#00ff00"}}}},
        "content": ["x"]}"##,
    );
    let styles = p.xml("word/styles.xml");
    let width = |name: &str| {
        let style = styles
            .elements()
            .find(|s| s.child("w:name").and_then(|n| n.attr("w:val")) == Some(name))
            .unwrap();
        style
            .descendants("w:tblStyleRowBandSize")
            .first()
            .map(|e| e.attr("w:val").unwrap().to_owned())
    };
    assert_eq!(width("a").as_deref(), Some("3"));
    assert_eq!(width("b"), None);
    assert_eq!(width("c").as_deref(), Some("1"));
    assert_eq!(width("d").as_deref(), Some("1"));
}

// 11
#[test]
fn the_result_of_a_field_is_no_place() {
    let toc = [
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> TOC \o "1-3" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>e1</w:t></w:r></w:p>"#,
        "<w:p><w:r><w:t>e2</w:t></w:r></w:p>",
        r#"<w:p><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
    ]
    .concat();
    let file = body(&[toc, p("end")].concat());
    refused(
        file.clone(),
        r#"{"after": 1, "content": ["n"]}"#,
        "inside of a field",
    );
    let done = edit(file, r#"{"after": 3, "content": ["n"]}"#);
    assert_eq!(shape(&done), "e1|e2||n|end|S");
}

// 14
#[test]
fn large_numbers_of_notes_are_not_given_twice() {
    let file = made(
        r#"["a", {"type": "footnote", "content": "1"}, {"type": "footnote", "content": "2"}, "b"]"#,
    );
    let mut file = file;
    for part in ["word/document.xml", "word/footnotes.xml"] {
        file = in_part(&file, part, |t| {
            let mut t = t.to_owned();
            for name in ["w:footnote", "w:footnoteReference"] {
                t = t
                    .replace(
                        &format!(r#"<{name} w:id="1""#),
                        &format!(r#"<{name} w:id="2147483647""#),
                    )
                    .replace(
                        &format!(r#"<{name} w:id="2""#),
                        &format!(r#"<{name} w:id="2146483648""#),
                    );
            }
            t
        });
    }
    let done = edit(
        file,
        r#"{"content": [["n", {"type": "footnote", "content": "3"}]]}"#,
    );
    let notes = done.xml("word/footnotes.xml");
    let mut ids: Vec<_> = notes.elements().filter_map(|n| n.attr("w:id")).collect();
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!((all, ids.len()), (5, 5));
}

// 15
#[test]
fn one_part_is_not_two_kinds_of_notes() {
    let file = made(r#"["a", {"type": "footnote", "content": "1"}, "b"]"#);
    for kind in ["endnotes", "comments"] {
        let file = in_part(&file, "word/_rels/document.xml.rels", |t| {
            t.replace("</Relationships>", &format!(r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="footnotes.xml"/></Relationships>"#))
        });
        refused(file, r#"{"content": ["n"]}"#, "does not read");
    }
}

// 16
#[test]
fn numbers_of_lists_may_have_spaces_around_them() {
    let file = in_part(
        &made(r#"{"type": "enum", "items": ["a"]}"#),
        "word/numbering.xml",
        |t| {
            t.replace(r#"<w:num w:numId=""#, r#"<w:num w:numId=" "#)
                .replace(
                    r#"<w:abstractNum w:abstractNumId=""#,
                    r#"<w:abstractNum w:abstractNumId=" "#,
                )
        },
    );
    let done = try_edit(file, r#"{"content": [{"type": "list", "items": ["n"]}]}"#).unwrap();
    let lists = done.xml("word/numbering.xml");
    for key in ["w:numId", "w:abstractNumId"] {
        let mut ids: Vec<_> = lists
            .elements()
            .filter_map(|e| Some(e.attr(key)?.trim()))
            .collect();
        let all = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all);
        assert_eq!(all, 2);
    }
}

// 17 and 18
#[test]
fn places_that_are_gone_or_unclear_are_told() {
    let marked = |id: u32, name: &str| {
        format!(
            r#"<w:bookmarkStart w:id="{id}" w:name="{name}"/><w:p><w:r><w:t>{name}</w:t></w:r></w:p><w:bookmarkEnd w:id="{id}"/>"#
        )
    };
    let file = body(&[marked(1, "a"), p("end")].concat());
    let found = try_edit(
        file,
        r#"{"bookmark": "a", "content": ["n"]}, {"block": 1, "text": "x"}"#,
    )
    .err()
    .unwrap();
    assert!(
        found.len() == 1 && !found[0].contains("placeholders"),
        "{found:?}"
    );
    let file = body(&[marked(1, "a"), marked(1, "b"), p("end")].concat());
    refused(
        file,
        r#"{"bookmark": "a", "content": ["n"]}"#,
        "the same number",
    );
}

#[test]
fn many_lists_stay_quick() {
    let mut items = String::new();
    for i in 0..5_000 {
        let _ = write!(
            items,
            r#"{}["e", {{"type": "enum", "start": {}, "items": ["x"]}}, {{"type": "enum", "items": ["x"]}}]"#,
            if i > 0 { "," } else { "" },
            i % 7 + 1
        );
    }
    let start = Instant::now();
    let p = render(&format!(
        r#"{{"hieratic": 1, "content": [{{"type": "enum", "items": [{items}]}}]}}"#
    ));
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    assert!(p.parts["word/numbering.xml"].len() < 20 << 20);
}
