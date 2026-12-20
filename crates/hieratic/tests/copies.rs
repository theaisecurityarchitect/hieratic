//! Notes, comments, charts and diagrams in parts of a file that are written
//! once for every entry of a list.

mod common;

use common::{Package, text_of};
use hieratic::xml::Element;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};

const DATA: &str = r#"{"year": "2026", "shops": [
    {"name": "North", "a": 5, "b": 7, "staff": [{"who": "Ada"}, {"who": "Ben"}]},
    {"name": "South", "a": 9, "b": 3, "staff": []},
    {"name": "West", "a": 2, "b": 8, "staff": [{"who": "Cy"}]}]}"#;

const CHART: &str = r#"{"type": "chart", "kind": "column", "title": "{{ shop.name }}", "height": "5cm",
    "categories": ["Q1"], "series": [{"name": "s", "values": [111]}]}"#;

fn file(content: &str) -> Vec<u8> {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let made =
        hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"));
    with(&made, &[], |name, text| {
        if name.starts_with("word/charts/chart") {
            text.replace(">111<", ">{{ shop.a }}<")
        } else {
            text
        }
    })
}

/// The file with other texts in its parts, and more parts.
fn with(archive: &[u8], more: &[(&str, &str)], change: impl Fn(&str, String) -> String) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    for entry in read(archive, ZipLimits::default()).unwrap() {
        let data = match String::from_utf8(entry.data) {
            Ok(text) => change(&entry.name, text).into_bytes(),
            Err(e) => e.into_bytes(),
        };
        zip.add(&entry.name, &data).unwrap();
    }
    for (name, data) in more {
        zip.add(name, data.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

fn try_fill(file: Vec<u8>, data: &str) -> Result<Vec<u8>, String> {
    let mut files = Files::new();
    files.insert("f.docx", file);
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(
        r#"{{"hieratic": 1, "edit": "f.docx", "data": {data}, "changes": [{{"fill": true}}]}}"#
    );
    hieratic::render(json.as_bytes(), &options).map_err(|e| e.to_string())
}

fn fill(file: Vec<u8>) -> Package {
    let p = Package::open(&try_fill(file, DATA).unwrap_or_else(|e| panic!("{e}")));
    p.assert_sound();
    for (name, data) in &p.parts {
        let text = String::from_utf8_lossy(data);
        assert!(
            !text.contains("{{") && !text.contains('\u{1}') || name.ends_with(".xlsx"),
            "{name}: {text}"
        );
    }
    p
}

/// The notes in the order their signs stand in the text.
fn notes(p: &Package, sign: &str, part: &str, name: &str) -> Vec<String> {
    let root = p.xml(part);
    let all: Vec<(String, String)> = root
        .elements()
        .filter(|e| e.name == name)
        .map(|e| {
            (
                e.attr("w:id").unwrap().to_owned(),
                text_of(e).trim().to_owned(),
            )
        })
        .collect();
    let document = p.document();
    let signs = document.descendants(sign);
    let shown = signs.iter().map(|s| {
        let id = s.attr("w:id").unwrap();
        let found: Vec<_> = all.iter().filter(|(n, _)| n == id).collect();
        assert_eq!(found.len(), 1, "{id}");
        found[0].1.clone()
    });
    shown.collect()
}

fn footnotes(p: &Package) -> Vec<String> {
    notes(p, "w:footnoteReference", "word/footnotes.xml", "w:footnote")
}

#[test]
fn every_copy_has_a_note_of_its_own() {
    let p = fill(file(
        r#""{{#each shops as shop}}",
        ["{{ shop.name }}", {"type": "footnote", "content": "On {{ shop.name }}, {{ year }}."}],
        ["{{#each shop.staff as one}}x", {"type": "footnote", "content": "By {{ one.who }} of {{ shop.name }}."}, "{{/each}}"],
        "{{/each}}",
        ["End", {"type": "footnote", "content": "Of {{ year }}."}]"#,
    ));
    assert_eq!(
        footnotes(&p),
        [
            "On North, 2026.",
            "By Ada of North.",
            "By Ben of North.",
            "On South, 2026.",
            "On West, 2026.",
            "By Cy of West.",
            "Of 2026."
        ]
    );
}

#[test]
fn comments_come_with_their_answers() {
    let p = fill(file(
        r#""{{#each shops as shop}}",
        ["See ", {"type": "comment", "text": "this", "comment": "Check {{ shop.name }}.", "author": "A",
          "replies": [{"comment": "Done for {{ shop.name }}.", "author": "B"}]}, "."],
        "{{/each}}",
        ["And ", {"type": "comment", "text": "that", "comment": "In {{ year }}.", "author": "A"}]"#,
    ));
    let told = notes(&p, "w:commentReference", "word/comments.xml", "w:comment");
    assert_eq!(
        told,
        [
            "Check North.",
            "Done for North.",
            "Check South.",
            "Done for South.",
            "Check West.",
            "Done for West.",
            "In 2026."
        ]
    );
    // The marks around the text go with the sign.
    let document = p.document();
    let ids = |name: &str| -> Vec<String> {
        let all = document.descendants(name);
        all.iter()
            .map(|e| e.attr("w:id").unwrap().to_owned())
            .collect()
    };
    let signs = ids("w:commentReference");
    assert_eq!(ids("w:commentRangeStart"), signs);
    assert_eq!(ids("w:commentRangeEnd"), signs);
    // Every answer belongs to the comment in front of it.
    let comments = p.xml("word/comments.xml");
    let known: Vec<String> = signs
        .iter()
        .map(|id| {
            let comment = comments
                .elements()
                .find(|c| c.attr("w:id") == Some(id))
                .unwrap();
            comment
                .child("w:p")
                .unwrap()
                .attr("w14:paraId")
                .unwrap()
                .to_owned()
        })
        .collect();
    let threads = p.xml("word/commentsExtended.xml");
    for pair in known[..6].chunks(2) {
        let of = |id: &str| -> Option<String> {
            let mut all = threads
                .elements()
                .filter(|e| e.attr("w15:paraId") == Some(id));
            let e = all.next().unwrap();
            assert!(all.next().is_none());
            e.attr("w15:paraIdParent").map(str::to_owned)
        };
        assert_eq!(of(&pair[0]), None);
        assert_eq!(of(&pair[1]).as_ref(), Some(&pair[0]));
    }
}

#[test]
fn what_is_left_out_needs_no_values() {
    // There is no "shop" if there are no shops, and no "gone".
    let form = file(&format!(
        r#""{{{{#each shops as shop}}}}",
        ["{{{{ shop.name }}}}", {{"type": "footnote", "content": "On {{{{ shop.name }}}}."}}], {CHART},
        "{{{{/each}}}}",
        ["Kept{{{{#if gone}}}}", {{"type": "footnote", "content": "It is {{{{ gone }}}}."}}, "{{{{/if}}}}"],
        ["End", {{"type": "footnote", "content": "Of {{{{ year }}}}."}}]"#
    ));
    let out = try_fill(form, r#"{"year": 2026, "shops": []}"#).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&out);
    p.assert_sound();
    assert_eq!(footnotes(&p), ["Of 2026."]);
    let names: Vec<&String> = p.parts.keys().collect();
    assert!(
        !names
            .iter()
            .any(|n| n.contains("chart") || n.ends_with(".xlsx")),
        "{names:?}"
    );
    assert!(!p.raw("word/footnotes.xml").contains("{{"));
}

#[test]
fn every_copy_has_a_chart_of_its_own() {
    let p = fill(file(&format!(
        r#""{{{{#each shops as shop}}}}", {CHART}, "{{{{/each}}}}""#
    )));
    let links = p.xml("word/_rels/document.xml.rels");
    let document = p.document();
    let charts: Vec<Element> = document
        .descendants("c:chart")
        .iter()
        .map(|c| {
            let id = c.attr("r:id").unwrap();
            let link = links.elements().find(|r| r.attr("Id") == Some(id)).unwrap();
            p.xml(&format!("word/{}", link.attr("Target").unwrap()))
        })
        .collect();
    let said: Vec<(String, String)> = charts
        .iter()
        .map(|c| {
            let title = c.descendants("c:title")[0].descendants("a:t")[0].text();
            let value = c.descendants("c:val")[0].descendants("c:v")[0].text();
            (title, value)
        })
        .collect();
    let want = [("North", "5"), ("South", "9"), ("West", "2")];
    assert_eq!(said, want.map(|(a, b)| (a.to_owned(), b.to_owned())));
    // The one of the file has gone, and each has its workbook.
    let count = |end: &str| p.parts.iter().filter(|(n, _)| n.ends_with(end)).count();
    assert_eq!(count(".xlsx"), 3);
    let parts = p
        .parts
        .iter()
        .filter(|(n, _)| n.starts_with("word/charts/chart"));
    assert_eq!(parts.count(), 3);
}

#[test]
fn every_copy_has_a_diagram_of_its_own() {
    const SPACES: &str = r#"xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
    let data = format!(
        r#"<dgm:dataModel {SPACES}><dgm:ptLst><dgm:pt modelId="1"><dgm:t><a:bodyPr/><a:p><a:r><a:t>{{{{ shop.name }}}}</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst><dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" relId="rId91" minVer="http://schemas.openxmlformats.org/drawingml/2006/diagram"/></a:ext></dgm:extLst></dgm:dataModel>"#
    );
    let drawing = r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dsp:spTree><a:p><a:r><a:t>{{ shop.name }}</a:t></a:r></a:p></dsp:spTree></dsp:drawing>"#;
    let base = file(r#""{{#each shops as shop}}", "HERE", "{{/each}}""#);
    let frame = format!(
        r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="900000" cy="900000"/><wp:docPr id="7" name="D"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds {SPACES} r:dm="rId90" r:lo="rId92" r:qs="rId92" r:cs="rId92"/></a:graphicData></a:graphic></wp:inline></w:drawing>"#
    );
    let form = with(
        &base,
        &[
            ("word/diagrams/data1.xml", &data),
            ("word/diagrams/drawing1.xml", drawing),
        ],
        |name, text| {
            match name {
            "[Content_Types].xml" => text.replace("</Types>", r#"<Override PartName="/word/diagrams/data1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml"/><Override PartName="/word/diagrams/drawing1.xml" ContentType="application/vnd.ms-office.drawingml.diagramDrawing+xml"/></Types>"#),
            "word/_rels/document.xml.rels" => text.replace("</Relationships>", r#"<Relationship Id="rId90" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="diagrams/data1.xml"/><Relationship Id="rId91" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing" Target="diagrams/drawing1.xml"/></Relationships>"#),
            "word/document.xml" => text.replace("<w:t xml:space=\"preserve\">HERE</w:t>", &frame),
            _ => text,
        }
        },
    );
    let p = Package::open(&try_fill(form, DATA).unwrap_or_else(|e| panic!("{e}")));
    let links = p.xml("word/_rels/document.xml.rels");
    let part = |id: &str| {
        let link = links.elements().find(|r| r.attr("Id") == Some(id)).unwrap();
        p.xml(&format!("word/{}", link.attr("Target").unwrap()))
    };
    let document = p.document();
    let shown: Vec<(String, String)> = document
        .descendants("dgm:relIds")
        .iter()
        .map(|e| {
            let data = part(e.attr("r:dm").unwrap());
            let picture = part(
                data.descendants("dsp:dataModelExt")[0]
                    .attr("relId")
                    .unwrap(),
            );
            (
                data.descendants("a:t")[0].text(),
                picture.descendants("a:t")[0].text(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        ["North", "South", "West"].map(|s| (s.to_owned(), s.to_owned()))
    );
}

/// A text box as Word writes it: once for itself, once for older programs.
fn boxed() -> Vec<u8> {
    let inner = |id: usize| {
        format!(
            r#"<w:txbxContent><w:p><w:bookmarkStart w:id="{id}" w:name="spot"/><w:r><w:t>old</w:t></w:r><w:bookmarkEnd w:id="{id}"/></w:p><w:sdt><w:sdtPr><w:tag w:val="field"/><w:id w:val="77"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>old</w:t></w:r></w:p></w:sdtContent></w:sdt><w:p><w:r><w:t>rest</w:t></w:r></w:p></w:txbxContent>"#
        )
    };
    let both = format!(
        r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="1800000" cy="900000"/><wp:docPr id="5" name="B"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1800000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx>{}</wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape id="b" style="width:141pt;height:70pt"><v:textbox>{}</v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#,
        inner(40),
        inner(40)
    );
    with(&file(r#""HERE", "End""#), &[], |name, text| {
        if name == "word/document.xml" {
            text.replace("<w:t xml:space=\"preserve\">HERE</w:t>", &both)
        } else {
            text
        }
    })
}

fn change(file: Vec<u8>, changes: &str) -> Result<Package, String> {
    let mut files = Files::new();
    files.insert("f.docx", file);
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", "changes": [{changes}]}}"#);
    let out = hieratic::render(json.as_bytes(), &options).map_err(|e| e.to_string())?;
    Ok(Package::open(&out))
}

#[test]
fn both_copies_of_a_text_box_change() {
    let texts = |p: &Package| -> Vec<String> {
        let document = p.document();
        let all = document.descendants("w:txbxContent");
        all.iter().map(|b| text_of(b)).collect()
    };
    let p = change(boxed(), r#"{"bookmark": "spot", "text": "new"}"#).unwrap();
    assert_eq!(texts(&p), ["newoldrest", "newoldrest"]);
    let p = change(
        boxed(),
        r#"{"bookmark": "spot", "content": ["A", {"type": "table", "rows": [["b"]]}]},
           {"control": "field", "content": ["C", "D"]}"#,
    )
    .unwrap();
    assert_eq!(texts(&p), ["AbCDrest", "AbCDrest"]);
    for (content, what) in [
        (
            r#"["x", {"type": "footnote", "content": "n"}]"#,
            "takes no note",
        ),
        (
            r#"{"type": "section", "content": ["S"]}"#,
            "takes no section",
        ),
        (
            r#"{"type": "rect", "width": "1cm", "height": "1cm"}"#,
            "takes no shape",
        ),
    ] {
        let e = change(
            boxed(),
            &format!(r#"{{"bookmark": "spot", "content": [{content}]}}"#),
        )
        .err()
        .unwrap();
        assert!(e.contains(what), "{e}");
    }
}

#[test]
fn a_place_in_a_note_takes_content() {
    let form = file(
        r#"["A", {"type": "footnote", "content": ["First.", {"type": "paragraph", "label": "spot", "text": "old"}]}]"#,
    );
    let p = change(form, r#"{"bookmark": "spot", "content": ["One", "Two"]}"#).unwrap();
    p.assert_sound();
    assert_eq!(footnotes(&p), ["First.OneTwo"]);
    let notes = p.xml("word/footnotes.xml");
    let styles = notes.descendants("w:pStyle");
    assert_eq!(
        styles
            .iter()
            .filter(|s| s.attr("w:val") == Some("FootnoteText"))
            .count(),
        3
    );
}

#[test]
fn a_section_does_not_go_into_a_cell_by_a_bookmark() {
    let form = file(
        r#"{"type": "table", "rows": [[{"type": "paragraph", "label": "spot", "text": "old"}]]}"#,
    );
    let e = change(
        form,
        r#"{"bookmark": "spot", "content": {"type": "section", "content": ["S"]}}"#,
    )
    .err()
    .unwrap();
    assert!(e.contains("takes no section"), "{e}");
}
