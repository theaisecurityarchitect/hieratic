//! Writes the index and the marks for it.

use super::{Body, field};
use crate::docx::props::RunExtra;
use crate::index::{Index, IndexEntry, IndexPages, lines};
use crate::model::{Block, Inl, TextProps};
use crate::xml::Xml;

/// The marks in a line of text. Those in notes are found with the blocks of
/// the notes.
fn marks<'d>(items: &'d [Inl], out: &mut Vec<&'d IndexEntry>) {
    for item in items {
        match item {
            Inl::IndexEntry(e) => out.push(e),
            Inl::Span(s) => marks(&s.text.0, out),
            Inl::Link(l) => marks(&l.text.0, out),
            Inl::Comment(c) => marks(&c.text.0, out),
            _ => {}
        }
    }
}

impl Body<'_> {
    /// Writes a mark for the index, with the text it shows.
    pub(super) fn index_entry(
        &self,
        x: &mut Xml,
        e: &IndexEntry,
        base: &TextProps,
        extra: RunExtra,
    ) {
        let theme = &self.doc.theme;
        let props = base.merged(&e.props);
        if let Some(text) = &e.text {
            super::run_text(x, text, &props, extra, theme);
        }
        field(x, &e.code(), "", false, &props, extra, theme);
    }

    /// Writes the index: a field with the terms it will list. Word adds the
    /// pages.
    pub(super) fn index(&mut self, x: &mut Xml, index: &Index, width: i32) {
        let mut found = Vec::new();
        super::walk(&self.doc.content.0, &mut |b| match b {
            Block::Par(p) => marks(&p.text.0, &mut found),
            Block::Heading(h) => marks(&h.text.0, &mut found),
            Block::Quote(q) => {
                if let Some(a) = &q.attribution {
                    marks(&a.0, &mut found);
                }
            }
            Block::Figure(f) => {
                if let Some(c) = &f.caption {
                    marks(&c.0, &mut found);
                }
            }
            _ => {}
        });
        let par = |x: &mut Xml, style: &str, tab: bool| {
            x.open("w:p", &[]).open("w:pPr", &[]).val("w:pStyle", style);
            if tab {
                x.open("w:tabs", &[]);
                x.empty(
                    "w:tab",
                    &[
                        ("w:val", "right"),
                        ("w:leader", "dot"),
                        ("w:pos", &width.to_string()),
                    ],
                );
                x.close("w:tabs");
            }
            x.close("w:pPr");
        };
        let text = |x: &mut Xml, t: &str| {
            x.open("w:r", &[])
                .leaf("w:t", &[("xml:space", "preserve")], t)
                .close("w:r");
        };
        let mark = |x: &mut Xml, kind: &str| {
            x.open("w:r", &[])
                .empty("w:fldChar", &[("w:fldCharType", kind)])
                .close("w:r");
        };
        if let Some(title) = &index.title {
            par(x, "TOCHeading", false);
            text(x, title);
            x.close("w:p");
        }
        let begin = |x: &mut Xml| {
            x.open("w:r", &[]);
            x.empty(
                "w:fldChar",
                &[("w:fldCharType", "begin"), ("w:dirty", "true")],
            );
            x.close("w:r").open("w:r", &[]);
            x.leaf(
                "w:instrText",
                &[("xml:space", "preserve")],
                &format!(" {} ", index.code()),
            );
            x.close("w:r");
            mark(x, "separate");
        };
        let mut started = false;
        let right = index.pages == IndexPages::Right;
        for line in lines(found.into_iter()) {
            if self.tick(x) {
                return;
            }
            if let Some(letter) = line.letter.filter(|_| index.letters) {
                par(x, "IndexHeading", false);
                if !std::mem::replace(&mut started, true) {
                    begin(x);
                }
                text(x, &letter.to_string());
                x.close("w:p");
            }
            par(x, &format!("Index{}", line.level + 1), right);
            if !std::mem::replace(&mut started, true) {
                begin(x);
            }
            match &line.see {
                Some(see) => text(x, &format!("{}, {see}", line.term)),
                None => text(x, &line.term),
            }
            x.close("w:p");
        }
        x.open("w:p", &[]);
        if !started {
            begin(x);
        }
        mark(x, "end");
        x.close("w:p");
    }
}
