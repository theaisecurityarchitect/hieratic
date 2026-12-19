//! Word files written by hand, part by part, for what no program writes.

use hieratic::zip::ZipWriter;

pub const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
pub const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

/// A Word file written by hand, part by part.
pub struct Raw {
    /// The name of the main part.
    pub main: &'static str,
    /// What stands in the body.
    pub body: String,
    /// The relationships of the main part, as XML.
    pub links: String,
    /// More content types, as XML.
    pub types: String,
    /// More parts.
    pub parts: Vec<(String, String)>,
    /// The name of the part with the relationships of the main part,
    /// if it is not the usual one.
    pub links_name: Option<&'static str>,
}

impl Raw {
    pub fn new(body: &str) -> Self {
        Self {
            main: "word/document.xml",
            body: body.to_owned(),
            links: String::new(),
            types: String::new(),
            parts: Vec::new(),
            links_name: None,
        }
    }

    pub fn link(mut self, id: &str, kind: &str, target: &str, outside: bool) -> Self {
        let mode = if outside {
            r#" TargetMode="External""#
        } else {
            ""
        };
        self.links.push_str(&format!(
            r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"{mode}/>"#
        ));
        self
    }

    pub fn part(mut self, name: &str, text: &str) -> Self {
        self.parts.push((name.to_owned(), text.to_owned()));
        self
    }

    pub fn file(&self) -> Vec<u8> {
        let rels = |inner: &str| {
            format!(
                r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{inner}</Relationships>"#
            )
        };
        let mut zip = ZipWriter::new();
        zip.add(
            "[Content_Types].xml",
            format!(
                r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/{}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>{}</Types>"#,
                self.main, self.types
            )
            .as_bytes(),
        )
        .unwrap();
        zip.add(
            "_rels/.rels",
            rels(&format!(
                r#"<Relationship Id="rId1" Type="{REL}/officeDocument" Target="{}"/>"#,
                self.main
            ))
            .as_bytes(),
        )
        .unwrap();
        zip.add(
            self.main,
            format!(
                r#"{HEAD}<w:document {NS}><w:body>{}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#,
                self.body
            )
            .as_bytes(),
        )
        .unwrap();
        let (folder, name) = self.main.rsplit_once('/').unwrap();
        let usual = format!("{folder}/_rels/{name}.rels");
        zip.add(
            self.links_name.unwrap_or(&usual),
            rels(&self.links).as_bytes(),
        )
        .unwrap();
        for (name, text) in &self.parts {
            zip.add(name, text.as_bytes()).unwrap();
        }
        zip.finish().unwrap()
    }
}

pub fn p(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

pub fn cell(inner: &str) -> String {
    format!(r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{inner}</w:tc>"#)
}

pub fn table(rows: &str) -> String {
    format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>{rows}</w:tbl>"#
    )
}

pub fn row(cells: &[&str]) -> String {
    let cells: String = cells.iter().map(|c| cell(&p(c))).collect();
    format!("<w:tr>{cells}</w:tr>")
}
