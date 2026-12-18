//! Writes the content of a document: paragraphs, lists, tables and the
//! sections they stand in.

use std::collections::BTreeMap;

use crate::docx::lists::{Abstract, DEFAULT_BULLETS, Level, Marker, Numbering};
use crate::docx::props::{ParExtra, RunExtra, border, ppr, rpr, shading};
use crate::docx::styles::{HEADING_NUM_ID, Styles};
use crate::docx::{Rels, rel};
use crate::model::{
    Block, Case, Cell, Code, Divider, Document, Heading, Highlight, Inl, Inline, Link, PageSetup,
    Par, ParProps, Quote, Row, Script, Slot, Space, Table, TextProps, Toc,
};
use crate::numbering::Pattern;
use crate::values::{
    Color, Dir, HAlign, Length, Line, LineSpacing, Sides, Size, Stroke, Underline, Width,
};
use crate::xml::Xml;

/// What surrounds the blocks being written.
#[derive(Debug, Clone, Default)]
pub struct BlockCx {
    /// The identifier of the style of plain paragraphs.
    pub style: Option<String>,
    /// Text properties that apply to all text.
    pub text: TextProps,
    /// The alignment of paragraphs that say nothing.
    pub align: Option<HAlign>,
    /// The indent from the left, in twips.
    pub indent: i32,
    /// The width available, in twips.
    pub avail: i32,
    /// The list the blocks are in: its identifier and the level of its items.
    pub list: Option<(u32, u8)>,
    /// Whether paragraphs of the same style stand close together.
    pub tight: bool,
    /// The space between the entries of the list around, if it names one.
    pub gap: Option<Size>,
    /// The bullets of the levels of the list around, for lists inside it
    /// that name none.
    pub markers: Vec<String>,
    /// Tab stops for paragraphs that have none of their own, for headers
    /// and footers of sections whose width differs from the document's.
    pub tabs: Option<Vec<crate::model::TabStop>>,
}

/// One entry of a table of contents.
#[derive(Debug, Clone)]
pub struct TocEntry {
    /// The level of the heading, from 1.
    pub level: u8,
    /// The number of the heading, if headings are numbered.
    pub number: Option<String>,
    /// The text of the heading.
    pub title: String,
    /// The bookmark at the heading.
    pub bookmark: String,
}

/// A header or footer, ready to be stored.
pub struct Extra {
    /// The name of the part, such as `word/header1.xml`.
    pub name: String,
    /// The XML of the part.
    pub xml: String,
    /// The relationships of the part.
    pub rels: Rels,
    /// Whether it is a header.
    pub header: bool,
}

/// Writes the content of one document.
pub struct Body<'a> {
    doc: &'a Document,
    /// The styles of the document.
    pub styles: Styles,
    /// The numbering definitions used.
    pub numbering: Numbering,
    /// Headers and footers.
    pub extras: Vec<Extra>,
    extra_cache: BTreeMap<String, usize>,
    bookmarks: BTreeMap<String, String>,
    next_id: u32,
    toc: Vec<TocEntry>,
    heading_marks: BTreeMap<*const Heading, String>,
    heading_pattern: Option<Pattern>,
    page_break: bool,
    col_break: bool,
    after_table: Option<f64>,
    /// The moment at which writing gives up.
    pub deadline: Option<std::time::Instant>,
    /// Whether writing gave up because it took too long.
    pub timed_out: bool,
    written: usize,
    header_count: usize,
    footer_count: usize,
    /// Whether any section has headers for even pages.
    pub even_headers: bool,
}

fn walk<'d>(blocks: &'d [Block], f: &mut impl FnMut(&'d Block)) {
    for block in blocks {
        f(block);
        match block {
            Block::Section(s) => walk(&s.content.0, f),
            Block::Quote(q) => walk(&q.content.0, f),
            Block::List(l) => l.items.iter().for_each(|i| walk(&i.0, f)),
            Block::Enum(e) => e.items.iter().for_each(|i| walk(&i.0, f)),
            Block::Table(t) => {
                for row in t.all_rows() {
                    for cell in &row.cells {
                        walk(&cell.0.content.0, f);
                    }
                }
            }
            _ => {}
        }
    }
}

/// A bookmark name Word accepts, made from a label: letters, digits and
/// underscores, a letter first, at most 40 characters.
fn bookmark_name(label: &str, taken: &mut std::collections::BTreeSet<String>) -> String {
    let mut base: String = label
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .take(30)
        .collect();
    if !base.chars().next().is_some_and(char::is_alphabetic) {
        base.insert(0, 'b');
    }
    // Word tells bookmarks apart without regard to case.
    let mut name = base.clone();
    let mut n = 1u32;
    while !taken.insert(name.to_lowercase()) {
        n += 1;
        name = format!("{base}_{n}");
    }
    name
}

impl<'a> Body<'a> {
    /// Prepares the writer: styles, bookmarks and the entries of tables of
    /// contents.
    pub fn new(doc: &'a Document) -> Self {
        let styles = Styles::new(doc);
        let heading_pattern = doc
            .styles
            .get("heading")
            .and_then(|s| s.numbering.as_deref())
            .and_then(|p| Pattern::parse(p).ok());
        let mut numbering = Numbering::default();
        if let Some(pattern) = &heading_pattern {
            let mut def = Abstract::default();
            for (l, level) in def.levels.iter_mut().enumerate() {
                *level = Some(Level {
                    marker: Marker::Number(pattern.clone(), true, 1),
                    at: 0,
                    body: 0,
                    style: Some(format!("Heading{}", l + 1)),
                    space_after: true,
                });
            }
            let id = numbering.add(def);
            debug_assert_eq!(id, HEADING_NUM_ID);
        }
        let mut bookmarks = BTreeMap::new();
        let mut taken = std::collections::BTreeSet::new();
        let mut toc = Vec::new();
        let mut heading_marks = BTreeMap::new();
        let mut counters = [0u32; 9];
        walk(&doc.content.0, &mut |block| {
            let label = match block {
                Block::Par(p) => p.label.as_ref(),
                Block::Heading(h) => h.label.as_ref(),
                Block::Table(t) => t.label.as_ref(),
                _ => None,
            };
            if let Some(label) = label {
                let name = bookmark_name(&label.0, &mut taken);
                bookmarks.insert(label.0.clone(), name);
            }
            if let Block::Heading(h) = block {
                let level = usize::from(h.level.clamp(1, 9));
                let number = match &heading_pattern {
                    Some(pattern) if h.numbered && h.outlined => {
                        counters[level - 1] += 1;
                        for c in &mut counters[level..] {
                            *c = 0;
                        }
                        Some(pattern.display(&counters[..level]))
                    }
                    _ => None,
                };
                if h.outlined {
                    let bookmark = format!("_Toc{:09}", toc.len() + 1);
                    heading_marks.insert(std::ptr::from_ref(h), bookmark.clone());
                    toc.push(TocEntry {
                        level: h.level,
                        number,
                        title: h.text.plain(),
                        bookmark,
                    });
                }
            }
        });
        Self {
            doc,
            styles,
            numbering,
            extras: Vec::new(),
            extra_cache: BTreeMap::new(),
            bookmarks,
            next_id: 1,
            toc,
            heading_marks,
            heading_pattern,
            page_break: false,
            col_break: false,
            after_table: None,
            deadline: None,
            timed_out: false,
            written: 0,
            header_count: 0,
            footer_count: 0,
            // Word switches odd and even pages on for the whole document.
            even_headers: std::iter::once(&doc.page)
                .chain(doc.content.0.iter().filter_map(|b| match b {
                    Block::Section(s) => Some(&s.page),
                    _ => None,
                }))
                .any(|p| p.even_header.is_some() || p.even_footer.is_some()),
        }
    }

    fn id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    // -----------------------------------------------------------------------
    // The body and its sections
    // -----------------------------------------------------------------------

    /// Writes the children of `w:body`.
    pub fn body(&mut self, x: &mut Xml, rels: &mut Rels) {
        let doc = self.doc;
        // The content is cut into Word sections: runs of blocks outside a
        // "section" element use the page setup of the document.
        let mut parts: Vec<(PageSetup, &[Block])> = Vec::new();
        let blocks = &doc.content.0;
        // Content that follows a section returns to the page setup of the
        // document, but not to its first page or its first page number.
        let resumed = doc.page.merged(&PageSetup::default());
        let mut start = 0;
        for (i, block) in blocks.iter().enumerate() {
            if let Block::Section(s) = block {
                if start < i {
                    let setup = if parts.is_empty() {
                        doc.page.clone()
                    } else {
                        resumed.clone()
                    };
                    parts.push((setup, &blocks[start..i]));
                }
                parts.push((doc.page.merged(&s.page), &s.content.0));
                start = i + 1;
            }
        }
        if start < blocks.len() || parts.is_empty() {
            let setup = if parts.is_empty() {
                doc.page.clone()
            } else {
                resumed
            };
            parts.push((setup, &blocks[start..]));
        }
        let count = parts.len();
        for (i, (setup, blocks)) in parts.into_iter().enumerate() {
            let last = i + 1 == count;
            let sect = self.sect_pr(&setup, rels, i == 0);
            let cx = BlockCx {
                avail: setup.column_width(),
                ..BlockCx::default()
            };
            if last {
                self.blocks(x, rels, blocks, &cx, None);
                self.flush_breaks(x);
                // Word wants a paragraph after a table at the end.
                if !blocks.is_empty() && ends_without_paragraph(blocks) {
                    tiny_par(x);
                }
                x.raw(&sect);
            } else {
                // The section ends in its last paragraph. If the last block
                // is not a paragraph, a small empty one carries the mark.
                let ends_in_par = matches!(blocks.last(), Some(Block::Par(_) | Block::Heading(_)));
                if ends_in_par {
                    self.blocks(x, rels, blocks, &cx, Some(&sect));
                } else {
                    self.blocks(x, rels, blocks, &cx, None);
                    self.flush_breaks(x);
                    x.open("w:p", &[]).open("w:pPr", &[]);
                    x.empty(
                        "w:spacing",
                        &[
                            ("w:before", "0"),
                            ("w:after", "0"),
                            ("w:line", "20"),
                            ("w:lineRule", "exact"),
                        ],
                    );
                    x.raw(&sect).close("w:pPr").close("w:p");
                }
            }
        }
    }

    fn extra_part(
        &mut self,
        content: &crate::model::Content,
        header: bool,
        setup: &PageSetup,
    ) -> usize {
        let width = setup.text_width();
        let tabs = (width != self.doc.page.text_width()).then(|| {
            let stop = |at: i32, align| crate::model::TabStop {
                at: Size(Length::pt(f64::from(at) / 20.0)),
                align,
                leader: crate::model::Leader::None,
            };
            // The stops of the style are set for the width of the
            // document's pages; they are replaced.
            let doc_width = self.doc.page.text_width();
            vec![
                stop(doc_width / 2, crate::model::TabAlign::Clear),
                stop(doc_width, crate::model::TabAlign::Clear),
                stop(width / 2, crate::model::TabAlign::Center),
                stop(width, crate::model::TabAlign::Right),
            ]
        });
        let cx = BlockCx {
            style: Some(if header { "Header" } else { "Footer" }.to_owned()),
            avail: width,
            tabs,
            ..BlockCx::default()
        };
        let mut rels = Rels::default();
        let mut inner = Xml::fragment();
        let breaks = (self.page_break, self.col_break);
        self.page_break = false;
        self.col_break = false;
        let after_table = std::mem::take(&mut self.after_table);
        self.blocks(&mut inner, &mut rels, &content.0, &cx, None);
        self.after_table = after_table;
        (self.page_break, self.col_break) = breaks;
        if inner.is_empty() {
            inner.open("w:p", &[]).open("w:pPr", &[]);
            inner.val("w:pStyle", if header { "Header" } else { "Footer" });
            inner.close("w:pPr").close("w:p");
        }
        let root = if header { "w:hdr" } else { "w:ftr" };
        let mut x = Xml::new();
        x.open(root, crate::docx::NAMESPACES);
        x.raw(&inner.finish());
        x.close(root);
        let xml = x.finish();
        let key = format!("{header}{xml}");
        if let Some(i) = self.extra_cache.get(&key) {
            return *i;
        }
        let counter = if header {
            &mut self.header_count
        } else {
            &mut self.footer_count
        };
        *counter += 1;
        let n = *counter;
        let name = format!("word/{}{n}.xml", if header { "header" } else { "footer" });
        self.extras.push(Extra {
            name,
            xml,
            rels,
            header,
        });
        self.extra_cache.insert(key, self.extras.len() - 1);
        self.extras.len() - 1
    }

    fn sect_pr(&mut self, setup: &PageSetup, rels: &mut Rels, first: bool) -> String {
        let theme = &self.doc.theme;
        let mut x = Xml::fragment();
        x.open("w:sectPr", &[]);
        // A page numbering without a footer gets a footer with the number.
        let auto_footer;
        let footer = match (&setup.footer, setup.numbering) {
            (None, Some(_)) => {
                auto_footer = crate::model::Content(vec![Block::Par(Par {
                    text: Inline(vec![Inl::PageNumber]),
                    par: ParProps {
                        align: Some(setup.number_align.unwrap_or(HAlign::Center)),
                        ..ParProps::default()
                    },
                    ..Par::default()
                })]);
                Some(&auto_footer)
            }
            (f, _) => f.as_ref(),
        };
        // Once even pages have their own headers anywhere, every section
        // needs them: a side that is not given repeats the usual one,
        // otherwise Word leaves it empty.
        let even = self.even_headers;
        let even_header = setup
            .even_header
            .as_ref()
            .or(setup.header.as_ref().filter(|_| even));
        let even_footer = setup.even_footer.as_ref().or(footer.filter(|_| even));
        let kinds = [
            ("default", setup.header.as_ref(), true),
            ("first", setup.first_header.as_ref(), true),
            ("even", even_header, true),
            ("default", footer, false),
            ("first", setup.first_footer.as_ref(), false),
            ("even", even_footer, false),
        ];
        for (kind, content, header) in kinds {
            let Some(content) = content else { continue };
            let index = self.extra_part(content, header, setup);
            let target = self.extras[index]
                .name
                .trim_start_matches("word/")
                .to_owned();
            let id = rels.add(
                if header { rel::HEADER } else { rel::FOOTER },
                &target,
                false,
            );
            x.empty(
                if header {
                    "w:headerReference"
                } else {
                    "w:footerReference"
                },
                &[("w:type", kind), ("r:id", &id)],
            );
        }
        if let Some(start) = setup.start
            && !first
        {
            x.val("w:type", start.word_name());
        }
        let (w, h) = setup.size();
        let (ws, hs) = (w.to_string(), h.to_string());
        if w > h {
            x.empty(
                "w:pgSz",
                &[("w:w", &ws), ("w:h", &hs), ("w:orient", "landscape")],
            );
        } else {
            x.empty("w:pgSz", &[("w:w", &ws), ("w:h", &hs)]);
        }
        let m = setup.margins();
        let distance = |d: Option<Size>, edge: i32| {
            d.map_or((edge / 2).clamp(0, 720), |s| s.0.twips())
                .to_string()
        };
        x.empty(
            "w:pgMar",
            &[
                ("w:top", &m.top.to_string()),
                ("w:right", &m.right.to_string()),
                ("w:bottom", &m.bottom.to_string()),
                ("w:left", &m.left.to_string()),
                ("w:header", &distance(setup.header_distance, m.top)),
                ("w:footer", &distance(setup.footer_distance, m.bottom)),
                (
                    "w:gutter",
                    &setup.gutter.map_or(0, |g| g.0.twips()).to_string(),
                ),
            ],
        );
        if let Some(stroke) = &setup.stroke {
            let mut inner = Xml::fragment();
            border(&mut inner, "w:top", &stroke.top, 24, theme);
            border(&mut inner, "w:left", &stroke.left, 24, theme);
            border(&mut inner, "w:bottom", &stroke.bottom, 24, theme);
            border(&mut inner, "w:right", &stroke.right, 24, theme);
            if !inner.is_empty() {
                x.open("w:pgBorders", &[("w:offsetFrom", "page")]);
                x.raw(&inner.finish()).close("w:pgBorders");
            }
        }
        if let Some(crate::model::LineNumbersSpec(Some(n))) = &setup.line_numbers {
            let every = n.every.to_string();
            // Word counts from the number after "start".
            let start = (n.start - 1).to_string();
            let distance = n.distance.map_or(360, |d| d.0.twips()).to_string();
            let restart = match n.restart {
                crate::model::LineNumberRestart::Page => "newPage",
                crate::model::LineNumberRestart::Section => "newSection",
                crate::model::LineNumberRestart::Never => "continuous",
            };
            x.empty(
                "w:lnNumType",
                &[
                    ("w:countBy", &every),
                    ("w:start", &start),
                    ("w:distance", &distance),
                    ("w:restart", restart),
                ],
            );
        }
        if setup.numbering.is_some() || setup.number_start.is_some() {
            let fmt = setup.numbering.map_or("decimal", |n| n.0.fmt());
            match setup.number_start {
                Some(start) => x.empty(
                    "w:pgNumType",
                    &[("w:fmt", fmt), ("w:start", &start.to_string())],
                ),
                None => x.empty("w:pgNumType", &[("w:fmt", fmt)]),
            };
        }
        let cols = setup.columns.unwrap_or(1).max(1);
        let gap = setup
            .column_gutter
            .map_or(Length::mm(12.5).twips(), |g| g.0.twips())
            .to_string();
        if cols > 1 {
            let mut attrs = vec![("w:num", cols.to_string()), ("w:space", gap)];
            if setup.column_rule == Some(true) {
                attrs.push(("w:sep", "1".into()));
            }
            let attrs: Vec<(&str, &str)> = attrs.iter().map(|(k, v)| (*k, v.as_str())).collect();
            x.empty("w:cols", &attrs);
        } else {
            x.empty("w:cols", &[("w:space", "708")]);
        }
        if let Some(v) = setup.valign {
            x.val("w:vAlign", v.valign());
        }
        if setup.first_header.is_some() || setup.first_footer.is_some() {
            x.empty("w:titlePg", &[]);
        }
        x.close("w:sectPr");
        x.finish()
    }

    // -----------------------------------------------------------------------
    // Blocks
    // -----------------------------------------------------------------------

    /// Writes pending page and column breaks as a paragraph of their own,
    /// for places where no paragraph follows that could take them.
    fn flush_breaks(&mut self, x: &mut Xml) {
        if !self.page_break && !self.col_break {
            return;
        }
        x.open("w:p", &[]).open("w:pPr", &[]);
        x.empty(
            "w:spacing",
            &[
                ("w:before", "0"),
                ("w:after", "0"),
                ("w:line", "20"),
                ("w:lineRule", "exact"),
            ],
        );
        x.close("w:pPr").open("w:r", &[]);
        if self.page_break {
            x.empty("w:br", &[("w:type", "page")]);
        }
        if self.col_break {
            x.empty("w:br", &[("w:type", "column")]);
        }
        x.close("w:r").close("w:p");
        self.page_break = false;
        self.col_break = false;
    }

    /// Writes blocks. `sect` is a section mark for the last of them, which
    /// must then be a paragraph or a heading.
    pub fn blocks(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        blocks: &[Block],
        cx: &BlockCx,
        sect: Option<&str>,
    ) {
        let count = blocks.len();
        for (i, block) in blocks.iter().enumerate() {
            let sect = if i + 1 == count { sect } else { None };
            self.written += 1;
            if self.written.is_multiple_of(256)
                && let Some(deadline) = self.deadline
            {
                self.timed_out |= std::time::Instant::now() >= deadline;
            }
            if self.timed_out {
                return;
            }
            // Two tables in a row would grow together in Word: a paragraph
            // one point high keeps them apart.
            if i > 0 && matches!(block, Block::Table(_)) && matches!(blocks[i - 1], Block::Table(_))
            {
                tiny_par(x);
            }
            match block {
                Block::Par(p) => self.par(x, rels, p, cx, sect),
                Block::Heading(h) => self.heading(x, rels, h, cx, sect),
                Block::List(l) => self.list(x, rels, block, &l.items, cx),
                Block::Enum(e) => self.list(x, rels, block, &e.items, cx),
                Block::Table(t) => {
                    self.flush_breaks(x);
                    if let Some(above) = t.above
                        && above.0.0 > 0.0
                    {
                        // A table has no space of its own in Word: a
                        // paragraph of that height stands in for it.
                        self.space(x, &Space { amount: above });
                    }
                    self.table(x, rels, t, cx);
                    self.after_table = Some(t.below.map_or(8.0, |b| b.0.0));
                    continue;
                }
                Block::Pagebreak => {
                    // Two breaks in a row are two pages.
                    if self.page_break {
                        self.flush_breaks(x);
                    }
                    self.page_break = true;
                }
                Block::Colbreak => {
                    if self.col_break {
                        self.flush_breaks(x);
                    }
                    self.col_break = true;
                }
                // Sections are cut out by `body`; elsewhere the model does
                // not allow them.
                Block::Section(s) => self.blocks(x, rels, &s.content.0, cx, None),
                Block::Toc(t) => {
                    self.flush_breaks(x);
                    self.toc(x, t, cx);
                }
                Block::Quote(q) => self.quote(x, rels, q, cx),
                Block::Code(c) => self.code(x, c, cx),
                Block::Divider(d) => self.divider(x, d, cx),
                Block::Space(s) => self.space(x, s),
            }
            self.after_table = None;
        }
    }

    /// Opens a paragraph and writes its properties. Pending breaks are
    /// taken up here.
    #[allow(clippy::too_many_arguments)]
    fn open_par(
        &mut self,
        x: &mut Xml,
        style: Option<&str>,
        text: &TextProps,
        par: &ParProps,
        cx: &BlockCx,
        num: Option<(u32, u8)>,
        sect: Option<&str>,
    ) {
        let theme = &self.doc.theme;
        let mut par = par.clone();
        if par.alignment().is_none() {
            par.align = cx.align;
        }
        if cx.indent != 0 && num.is_none() {
            let own = par.indent.map_or(0.0, |l| l.0);
            par.indent = Some(Length::pt(f64::from(cx.indent) / 20.0 + own));
        }
        if cx.tight && par.tight.is_none() {
            par.tight = Some(true);
        }
        if par.tabs.is_none() {
            par.tabs = cx.tabs.clone();
        }
        // Word puts no space under a table. Text that follows one keeps a
        // little distance, unless it is a caption or brings its own.
        if let Some(space) = self.after_table.take() {
            let own_space = style.is_some_and(|s| s == "Caption" || s.starts_with("Heading"));
            if par.above.is_none() && !own_space {
                par.above = Some(Size(Length::pt(space)));
            }
        }
        // A list with a space of its own between its entries.
        if let Some(gap) = cx.gap {
            par.tight.get_or_insert(false);
            par.below.get_or_insert(gap);
            par.above.get_or_insert(Size(Length::ZERO));
        }
        if self.page_break {
            par.page_break_before = Some(true);
            self.page_break = false;
        }
        let mut mark = Xml::fragment();
        rpr(&mut mark, text, RunExtra::default(), theme);
        let mark = mark.finish();
        let extra = ParExtra {
            style,
            num,
            sect,
            mark: (!mark.is_empty()).then_some(mark.as_str()),
            ..ParExtra::default()
        };
        x.open("w:p", &[]);
        ppr(x, &par, text.dir, &extra, theme);
        if self.col_break {
            x.open("w:r", &[])
                .empty("w:br", &[("w:type", "column")])
                .close("w:r");
            self.col_break = false;
        }
    }

    fn bookmark_start(&mut self, x: &mut Xml, name: &str) -> u32 {
        let id = self.id();
        x.empty(
            "w:bookmarkStart",
            &[("w:id", &id.to_string()), ("w:name", name)],
        );
        id
    }

    fn bookmark_end(x: &mut Xml, id: u32) {
        x.empty("w:bookmarkEnd", &[("w:id", &id.to_string())]);
    }

    fn par(&mut self, x: &mut Xml, rels: &mut Rels, p: &Par, cx: &BlockCx, sect: Option<&str>) {
        let style = match &p.style {
            Some(s) => Some(self.styles.id(&s.0).to_owned()),
            None => cx.style.clone(),
        };
        let text = cx.text.merged(&p.props);
        // The first paragraph of a list item carries the number.
        self.open_par(x, style.as_deref(), &text, &p.par, cx, None, sect);
        let mark = p
            .label
            .as_ref()
            .and_then(|l| self.bookmarks.get(&l.0).cloned());
        let id = mark.map(|name| self.bookmark_start(x, &name));
        self.inline(x, rels, &p.text.0, &text, None);
        if let Some(id) = id {
            Self::bookmark_end(x, id);
        }
        x.close("w:p");
    }

    fn heading(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        h: &Heading,
        cx: &BlockCx,
        sect: Option<&str>,
    ) {
        let style = match &h.style {
            Some(s) => self.styles.id(&s.0).to_owned(),
            None if !h.outlined => self.styles.unlisted_heading(h.level),
            None => format!("Heading{}", h.level),
        };
        let text = cx.text.merged(&h.props);
        // A heading that is not numbered leaves the numbering of its style.
        let num =
            (self.heading_pattern.is_some() && !h.numbered && h.outlined && h.style.is_none())
                .then_some((0, 0));
        let mut par = h.par.clone();
        if h.style.is_some() && par.outline_level.is_none() && h.outlined {
            par.outline_level = Some(h.level);
        }
        // Headings keep their own indent, also inside lists and quotes.
        let cx = BlockCx {
            tight: false,
            ..cx.clone()
        };
        self.open_par(x, Some(&style), &text, &par, &cx, num, sect);
        let mut ids = Vec::new();
        if let Some(name) = self.heading_marks.get(&std::ptr::from_ref(h)).cloned() {
            ids.push(self.bookmark_start(x, &name));
        }
        if let Some(name) = h
            .label
            .as_ref()
            .and_then(|l| self.bookmarks.get(&l.0).cloned())
        {
            ids.push(self.bookmark_start(x, &name));
        }
        self.inline(x, rels, &h.text.0, &text, None);
        for id in ids.into_iter().rev() {
            Self::bookmark_end(x, id);
        }
        x.close("w:p");
    }

    fn quote(&mut self, x: &mut Xml, rels: &mut Rels, q: &Quote, cx: &BlockCx) {
        let inner = BlockCx {
            style: Some("Quote".into()),
            ..cx.clone()
        };
        self.blocks(x, rels, &q.content.0, &inner, None);
        if let Some(who) = &q.attribution {
            let par = ParProps {
                align: Some(HAlign::End),
                ..ParProps::default()
            };
            let text = cx.text.clone();
            self.open_par(x, Some("Quote"), &text, &par, cx, None, None);
            let mut items = vec![Inl::Text("\u{2014} ".into())];
            items.extend(who.0.iter().cloned());
            let plain = TextProps {
                italic: Some(false),
                ..text
            };
            self.inline(x, rels, &items, &plain, None);
            x.close("w:p");
        }
    }

    fn code(&mut self, x: &mut Xml, c: &Code, cx: &BlockCx) {
        let text = cx.text.merged(&c.props);
        self.open_par(x, Some("Code"), &text, &c.par, cx, None, None);
        let theme = &self.doc.theme;
        let body = c.text.strip_suffix('\n').unwrap_or(&c.text);
        run_text(x, body, &text, RunExtra::default(), theme);
        x.close("w:p");
    }

    fn divider(&mut self, x: &mut Xml, d: &Divider, cx: &BlockCx) {
        let line = match &d.stroke {
            Stroke::Line(l) => l.clone(),
            _ => Line {
                paint: Some(Color::hex(0xA6A6A6)),
                ..Line::default()
            },
        };
        let none = Stroke::None;
        let par = ParProps {
            stroke: Some(Sides {
                left: none.clone(),
                top: none.clone(),
                right: none,
                bottom: Stroke::Line(line),
            }),
            above: Some(d.above.unwrap_or(Size(Length::pt(0.0)))),
            below: Some(d.below.unwrap_or(Size(Length::pt(8.0)))),
            line_spacing: Some(LineSpacing::Exact(Length::pt(6.0))),
            ..ParProps::default()
        };
        self.open_par(x, None, &TextProps::default(), &par, cx, None, None);
        x.close("w:p");
    }

    fn space(&mut self, x: &mut Xml, s: &Space) {
        let par = ParProps {
            above: Some(Size(Length::ZERO)),
            below: Some(Size(Length::ZERO)),
            line_spacing: Some(LineSpacing::Exact(Length::pt(s.amount.0.0.max(1.0)))),
            ..ParProps::default()
        };
        let text = TextProps {
            size: Some(Size(Length::pt(1.0))),
            ..TextProps::default()
        };
        self.open_par(x, None, &text, &par, &BlockCx::default(), None, None);
        x.close("w:p");
    }

    // -----------------------------------------------------------------------
    // Lists
    // -----------------------------------------------------------------------

    fn level_for(block: &Block, depth: usize, base: i32, inherited: &[String]) -> Option<Level> {
        match block {
            Block::List(l) => {
                let markers = if l.marker.0.is_empty() {
                    inherited
                } else {
                    &l.marker.0
                };
                let marker = markers
                    .get(depth)
                    .or(markers.last())
                    .cloned()
                    .unwrap_or_else(|| DEFAULT_BULLETS[depth % DEFAULT_BULLETS.len()].to_owned());
                Some(Level {
                    marker: Marker::Bullet(marker),
                    at: base + l.indent.map_or(360, |s| s.0.twips()),
                    body: l.body_indent.map_or(360, |s| s.0.twips()).max(60),
                    style: None,
                    space_after: false,
                })
            }
            Block::Enum(e) => {
                let pattern = Pattern::parse(&e.numbering).ok()?;
                // Numbers with the levels above them need more room.
                let room = if e.full {
                    360 + 180 * depth as i32
                } else {
                    360
                };
                Some(Level {
                    marker: Marker::Number(pattern, e.full, e.start),
                    at: base + e.indent.map_or(360, |s| s.0.twips()),
                    body: e.body_indent.map_or(room, |s| s.0.twips()).max(60),
                    style: None,
                    space_after: false,
                })
            }
            _ => None,
        }
    }

    fn list(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        block: &Block,
        items: &[crate::model::Item],
        cx: &BlockCx,
    ) {
        let (tight, gap, props) = match block {
            Block::List(l) => (l.tight, l.spacing, &l.props),
            Block::Enum(e) => (e.tight, e.spacing, &e.props),
            _ => return,
        };
        let gap = gap.or(cx.gap);
        // A space of its own between the entries wins over "tight".
        let tight = tight && gap.is_none();
        let list_text = cx.text.merged(props);
        // A list inside an item of another list is its next level. It
        // shares the numbering definition if its level is still free or
        // has the same shape; otherwise it gets a definition of its own.
        let (num_id, depth) = match cx.list {
            Some((parent, level)) if usize::from(level) + 1 < crate::model::MAX_LIST_LEVELS => {
                let depth = usize::from(level) + 1;
                let base = self
                    .numbering
                    .get(parent)
                    .and_then(|d| d.levels[depth - 1].as_ref())
                    .map_or(cx.indent, |l| l.text_at() - 360);
                let Some(wanted) = Self::level_for(block, depth, base, &cx.markers) else {
                    return;
                };
                let def = self.numbering.get_mut(parent);
                match def {
                    Some(def) if def.levels[depth].is_none() => {
                        def.levels[depth] = Some(wanted);
                        (parent, depth)
                    }
                    Some(def) if def.levels[depth].as_ref() == Some(&wanted) => (parent, depth),
                    _ => {
                        let mut own = self.numbering.get(parent).cloned().unwrap_or_default();
                        for l in &mut own.levels[depth + 1..] {
                            *l = None;
                        }
                        own.levels[depth] = Some(wanted);
                        (self.numbering.add(own), depth)
                    }
                }
            }
            // Deeper than Word's nine levels, or not in a list: a new list.
            _ => {
                let base = cx.indent - if cx.list.is_some() { 360 } else { 0 };
                let Some(level) = Self::level_for(block, 0, base.max(0), &cx.markers) else {
                    return;
                };
                let mut def = Abstract::default();
                def.levels[0] = Some(level);
                (self.numbering.add(def), 0)
            }
        };
        let text_at = self
            .numbering
            .get(num_id)
            .and_then(|d| d.levels[depth].as_ref())
            .map_or(720, Level::text_at);
        let style = self.styles.id("list").to_owned();
        let markers = match block {
            Block::List(l) if !l.marker.0.is_empty() => l.marker.0.clone(),
            _ => cx.markers.clone(),
        };
        for item in items {
            let inner = BlockCx {
                style: Some(style.clone()),
                text: list_text.clone(),
                align: cx.align,
                indent: text_at,
                avail: (cx.avail - (text_at - cx.indent)).max(720),
                list: Some((num_id, depth as u8)),
                tight,
                gap,
                markers: markers.clone(),
                tabs: None,
            };
            let mut blocks = item.0.as_slice();
            // The first paragraph carries the marker. An item that starts
            // with something else gets an empty paragraph for it.
            match blocks.first() {
                Some(Block::Par(p)) => {
                    let style_id = match &p.style {
                        Some(s) => self.styles.id(&s.0).to_owned(),
                        None => style.clone(),
                    };
                    let text = inner.text.merged(&p.props);
                    self.open_par(
                        x,
                        Some(&style_id),
                        &text,
                        &p.par,
                        &inner,
                        Some((num_id, depth as u8)),
                        None,
                    );
                    let mark = p
                        .label
                        .as_ref()
                        .and_then(|l| self.bookmarks.get(&l.0).cloned());
                    let id = mark.map(|name| self.bookmark_start(x, &name));
                    self.inline(x, rels, &p.text.0, &text, None);
                    if let Some(id) = id {
                        Self::bookmark_end(x, id);
                    }
                    x.close("w:p");
                    blocks = &blocks[1..];
                }
                _ => {
                    let text = inner.text.clone();
                    self.open_par(
                        x,
                        Some(&style),
                        &text,
                        &ParProps::default(),
                        &inner,
                        Some((num_id, depth as u8)),
                        None,
                    );
                    x.close("w:p");
                }
            }
            self.blocks(x, rels, blocks, &inner, None);
        }
    }

    // -----------------------------------------------------------------------
    // Text
    // -----------------------------------------------------------------------

    fn span_props(kind: &str) -> (TextProps, Option<&'static str>) {
        let mut p = TextProps::default();
        let mut style = None;
        match kind {
            "strong" => p.bold = Some(true),
            "emph" => p.italic = Some(true),
            "underline" => p.underline = Some(Underline(Some("single"))),
            "strike" => p.strike = Some(true),
            "highlight" => p.highlight = Some(Highlight::Marker("yellow")),
            "sub" => p.script = Some(Script::Sub),
            "super" => p.script = Some(Script::Super),
            "smallcaps" => p.smallcaps = Some(true),
            "upper" => p.case = Some(Case::Upper),
            "code" => style = Some("CodeChar"),
            _ => {}
        }
        (p, style)
    }

    /// Writes the runs of a line of text.
    pub fn inline(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        items: &[Inl],
        base: &TextProps,
        style: Option<&str>,
    ) {
        let theme = &self.doc.theme;
        let extra = RunExtra {
            style,
            no_proof: style == Some("CodeChar"),
            ..RunExtra::default()
        };
        for item in items {
            match item {
                Inl::Text(t) => run_text(x, t, base, extra, theme),
                Inl::Span(span) => {
                    let (preset, preset_style) = Self::span_props(&span.kind);
                    let props = base.merged(&preset).merged(&span.props);
                    let own = span.style.as_ref().map(|s| self.styles.id(&s.0).to_owned());
                    let style = own.as_deref().or(preset_style).or(style);
                    self.inline(x, rels, &span.text.0, &props, style);
                }
                Inl::Link(link) => self.link(x, rels, link, base),
                Inl::Linebreak => {
                    x.open("w:r", &[]);
                    rpr(x, base, extra, theme);
                    x.empty("w:br", &[]).close("w:r");
                }
                Inl::Tab => {
                    x.open("w:r", &[]);
                    rpr(x, base, extra, theme);
                    x.empty("w:tab", &[]).close("w:r");
                }
                Inl::PageNumber => simple_field(x, "PAGE", "1", base, extra, theme),
                Inl::PageCount => simple_field(x, "NUMPAGES", "1", base, extra, theme),
            }
        }
    }

    fn link(&mut self, x: &mut Xml, rels: &mut Rels, link: &Link, base: &TextProps) {
        let props = base.merged(&link.props);
        let mut attrs: Vec<(&str, String)> = Vec::new();
        match link.internal() {
            Some(label) => {
                let name = self.bookmarks.get(label).cloned().unwrap_or_default();
                attrs.push(("w:anchor", name));
            }
            None => attrs.push(("r:id", rels.add(rel::HYPERLINK, &link.to, true))),
        }
        if let Some(tip) = &link.tooltip {
            attrs.push(("w:tooltip", tip.chars().take(255).collect()));
        }
        attrs.push(("w:history", "1".into()));
        let attrs: Vec<(&str, &str)> = attrs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        x.open("w:hyperlink", &attrs);
        self.inline(x, rels, &link.text.0, &props, Some("Hyperlink"));
        x.close("w:hyperlink");
    }

    // -----------------------------------------------------------------------
    // Table of contents
    // -----------------------------------------------------------------------

    fn toc(&mut self, x: &mut Xml, toc: &Toc, cx: &BlockCx) {
        let entries: Vec<TocEntry> = self
            .toc
            .iter()
            .filter(|e| e.level <= toc.depth)
            .cloned()
            .collect();
        x.open("w:sdt", &[])
            .open("w:sdtPr", &[])
            .open("w:docPartObj", &[]);
        x.val("w:docPartGallery", "Table of Contents");
        x.empty("w:docPartUnique", &[]);
        x.close("w:docPartObj")
            .close("w:sdtPr")
            .open("w:sdtContent", &[]);
        if let Some(title) = &toc.title {
            x.open("w:p", &[])
                .open("w:pPr", &[])
                .val("w:pStyle", "TOCHeading")
                .close("w:pPr");
            x.open("w:r", &[])
                .leaf("w:t", &[("xml:space", "preserve")], title)
                .close("w:r");
            x.close("w:p");
        }
        let instr = format!(" TOC \\o \"1-{}\" \\h \\z \\u ", toc.depth);
        let field_start = |x: &mut Xml| {
            // Marked as out of date, so that Word works out the page
            // numbers when it opens the document.
            x.open("w:r", &[]);
            x.empty(
                "w:fldChar",
                &[("w:fldCharType", "begin"), ("w:dirty", "true")],
            );
            x.close("w:r").open("w:r", &[]);
            x.leaf("w:instrText", &[("xml:space", "preserve")], &instr);
            x.close("w:r").open("w:r", &[]);
            x.empty("w:fldChar", &[("w:fldCharType", "separate")]);
            x.close("w:r");
        };
        let tab_at = cx.avail.to_string();
        for (i, entry) in entries.iter().enumerate() {
            let style = format!("TOC{}", entry.level.clamp(1, 9));
            x.open("w:p", &[])
                .open("w:pPr", &[])
                .val("w:pStyle", &style);
            x.open("w:tabs", &[]);
            x.empty(
                "w:tab",
                &[("w:val", "right"), ("w:leader", "dot"), ("w:pos", &tab_at)],
            );
            x.close("w:tabs").close("w:pPr");
            if i == 0 {
                field_start(x);
            }
            x.open(
                "w:hyperlink",
                &[("w:anchor", &entry.bookmark), ("w:history", "1")],
            );
            let title = match &entry.number {
                Some(n) => format!("{n} {}", entry.title),
                None => entry.title.clone(),
            };
            x.open("w:r", &[])
                .leaf("w:t", &[("xml:space", "preserve")], &title)
                .close("w:r");
            x.open("w:r", &[]).empty("w:tab", &[]).close("w:r");
            x.open("w:r", &[])
                .empty("w:fldChar", &[("w:fldCharType", "begin")])
                .close("w:r");
            x.open("w:r", &[]);
            x.leaf(
                "w:instrText",
                &[("xml:space", "preserve")],
                &format!(" PAGEREF {} \\h ", entry.bookmark),
            );
            x.close("w:r");
            x.open("w:r", &[])
                .empty("w:fldChar", &[("w:fldCharType", "separate")])
                .close("w:r");
            x.open("w:r", &[])
                .empty("w:fldChar", &[("w:fldCharType", "end")])
                .close("w:r");
            x.close("w:hyperlink").close("w:p");
        }
        x.open("w:p", &[]);
        if entries.is_empty() {
            field_start(x);
        }
        x.open("w:r", &[])
            .empty("w:fldChar", &[("w:fldCharType", "end")])
            .close("w:r");
        x.close("w:p");
        x.close("w:sdtContent").close("w:sdt");
    }

    // -----------------------------------------------------------------------
    // Tables
    // -----------------------------------------------------------------------

    fn table(&mut self, x: &mut Xml, rels: &mut Rels, t: &Table, cx: &BlockCx) {
        let theme = &self.doc.theme;
        let (grid, ncols) = t.layout();
        let (widths, table_width) = column_widths(t, ncols, cx.avail);
        let header_rows = t.header.len();
        let style = match &t.style {
            Some(s) => self.styles.id(&s.0).to_owned(),
            None => "TableGrid".to_owned(),
        };
        x.open("w:tbl", &[]).open("w:tblPr", &[]);
        x.val("w:tblStyle", &style);
        match table_width {
            Some(w) => x.empty("w:tblW", &[("w:w", &w.to_string()), ("w:type", "dxa")]),
            None => x.empty("w:tblW", &[("w:w", "0"), ("w:type", "auto")]),
        };
        if let Some(align) = t.align {
            x.val(
                "w:jc",
                match align {
                    HAlign::Center => "center",
                    HAlign::Right | HAlign::End => "right",
                    _ => "left",
                },
            );
        }
        if cx.indent != 0 {
            x.empty(
                "w:tblInd",
                &[("w:w", &cx.indent.to_string()), ("w:type", "dxa")],
            );
        }
        // Lines: the style draws thin grey ones. A grid has none; "stroke"
        // replaces them.
        let stroke = match (&t.stroke, t.grid) {
            // In a grid only the lines that are named are drawn.
            (Some(s), true) if s.all.is_unset() => Some(crate::model::TableStroke {
                all: Stroke::None,
                lines: s.lines.clone(),
            }),
            (Some(s), _) => Some(s.clone()),
            (None, true) => Some(crate::model::TableStroke {
                all: Stroke::None,
                ..Default::default()
            }),
            (None, false) => None,
        };
        if let Some(s) = &stroke {
            let pick = |specific: &Stroke, general: &Stroke| -> Stroke {
                if specific.is_unset() {
                    general.clone()
                } else {
                    specific.clone()
                }
            };
            let outer = pick(&s.lines.outer, &s.all);
            let mut inner = Xml::fragment();
            border(&mut inner, "w:top", &pick(&s.lines.top, &outer), 0, theme);
            border(&mut inner, "w:left", &outer, 0, theme);
            border(
                &mut inner,
                "w:bottom",
                &pick(&s.lines.bottom, &outer),
                0,
                theme,
            );
            border(&mut inner, "w:right", &outer, 0, theme);
            border(
                &mut inner,
                "w:insideH",
                &pick(&s.lines.rows, &s.all),
                0,
                theme,
            );
            border(
                &mut inner,
                "w:insideV",
                &pick(&s.lines.columns, &s.all),
                0,
                theme,
            );
            if !inner.is_empty() {
                x.open("w:tblBorders", &[])
                    .raw(&inner.finish())
                    .close("w:tblBorders");
            }
        }
        if table_width.is_some() {
            x.val("w:tblLayout", "fixed");
        }
        if let Some(inset) = t.inset {
            x.open("w:tblCellMar", &[]);
            cell_margins(x, inset);
            x.close("w:tblCellMar");
        }
        let first_row = if header_rows > 0 && !t.grid { "1" } else { "0" };
        x.empty(
            "w:tblLook",
            &[
                ("w:val", if first_row == "1" { "0420" } else { "0400" }),
                ("w:firstRow", first_row),
                ("w:lastRow", "0"),
                ("w:firstColumn", "0"),
                ("w:lastColumn", "0"),
                ("w:noHBand", "0"),
                ("w:noVBand", "1"),
            ],
        );
        x.close("w:tblPr");
        x.open("w:tblGrid", &[]);
        for w in &widths {
            x.empty("w:gridCol", &[("w:w", &w.to_string())]);
        }
        x.close("w:tblGrid");

        let rows: Vec<&Row> = t.all_rows().collect();
        let header_line = stroke.as_ref().map(|s| s.lines.header.clone());
        let pad = t
            .inset
            .map_or(216, |s| s.left.0.twips() + s.right.0.twips());
        for (r, row) in rows.iter().enumerate() {
            let is_header = r < header_rows;
            x.open("w:tr", &[]);
            let mut trpr = Xml::fragment();
            if !t.breakable || row.breakable == Some(false) {
                trpr.empty("w:cantSplit", &[]);
            }
            if let Some(h) = row.height {
                let rule = if row.exact_height { "exact" } else { "atLeast" };
                trpr.empty(
                    "w:trHeight",
                    &[("w:val", &h.0.twips().to_string()), ("w:hRule", rule)],
                );
            }
            if is_header && t.repeat {
                trpr.empty("w:tblHeader", &[]);
            }
            if !trpr.is_empty() {
                x.open("w:trPr", &[]).raw(&trpr.finish()).close("w:trPr");
            }
            let mut c = 0;
            while c < ncols {
                let slot = grid[r].get(c).copied().unwrap_or(Slot::Empty);
                let (cell, span, merge): (Option<&Cell>, usize, Option<&str>) = match slot {
                    Slot::Start(i) => {
                        let cell = &row.cells[i].0;
                        let merge = (cell.rowspan > 1).then_some("restart");
                        (Some(cell), usize::from(cell.colspan), merge)
                    }
                    Slot::Continue(w) => (None, usize::from(w).max(1), Some("continue")),
                    Slot::Empty | Slot::Covered => (None, 1, None),
                };
                let span = span.min(ncols - c);
                let width: i32 = widths[c..c + span].iter().sum();
                x.open("w:tc", &[]).open("w:tcPr", &[]);
                x.empty("w:tcW", &[("w:w", &width.to_string()), ("w:type", "dxa")]);
                if span > 1 {
                    x.val("w:gridSpan", span);
                }
                match merge {
                    Some("restart") => {
                        x.val("w:vMerge", "restart");
                    }
                    Some(_) => {
                        x.empty("w:vMerge", &[]);
                    }
                    None => {}
                }
                let last_header = is_header && r + 1 == header_rows;
                let mut borders = Xml::fragment();
                if let Some(s) = cell.and_then(|c| c.stroke.as_ref()) {
                    border(&mut borders, "w:top", &s.top, 0, theme);
                    border(&mut borders, "w:left", &s.left, 0, theme);
                    let bottom = match (&s.bottom, &header_line) {
                        (Stroke::Unset, Some(h)) if last_header => h,
                        (b, _) => b,
                    };
                    border(&mut borders, "w:bottom", bottom, 0, theme);
                    border(&mut borders, "w:right", &s.right, 0, theme);
                } else if let (true, Some(h)) = (last_header, &header_line) {
                    border(&mut borders, "w:bottom", h, 0, theme);
                }
                if !borders.is_empty() {
                    x.open("w:tcBorders", &[])
                        .raw(&borders.finish())
                        .close("w:tcBorders");
                }
                let body_row = r.saturating_sub(header_rows);
                let fill = cell
                    .and_then(|c| c.fill)
                    .or(if is_header { t.fill.0.header } else { None })
                    .or(if is_header {
                        None
                    } else if body_row % 2 == 0 {
                        t.fill.0.odd
                    } else {
                        t.fill.0.even
                    })
                    .or(t.fill.0.all);
                if let Some(fill) = fill {
                    shading(x, fill, theme);
                }
                if let Some(inset) = cell.and_then(|c| c.inset) {
                    x.open("w:tcMar", &[]);
                    cell_margins(x, inset);
                    x.close("w:tcMar");
                }
                if let Some(v) = cell.and_then(|c| c.valign) {
                    x.val("w:vAlign", v.valign());
                }
                x.close("w:tcPr");
                match cell {
                    Some(cell) => {
                        let mut text = cx.text.merged(&t.props).merged(&cell.props);
                        if is_header && !t.grid && t.style.is_none() && text.is_bold().is_none() {
                            text.bold = Some(true);
                        }
                        let own_pad = cell
                            .inset
                            .map_or(pad, |s| s.left.0.twips() + s.right.0.twips());
                        let inner = BlockCx {
                            style: None,
                            text,
                            align: cell.align.or(t.column_align.get(c).copied()),
                            gap: None,
                            indent: 0,
                            avail: (width - own_pad).max(360),
                            list: None,
                            tight: false,
                            markers: Vec::new(),
                            tabs: None,
                        };
                        let breaks = (self.page_break, self.col_break);
                        self.page_break = false;
                        self.col_break = false;
                        self.after_table = None;
                        self.blocks(x, rels, &cell.content.0, &inner, None);
                        self.after_table = None;
                        (self.page_break, self.col_break) = breaks;
                        // A cell ends with a paragraph.
                        if ends_without_paragraph(&cell.content.0) {
                            x.empty("w:p", &[]);
                        }
                    }
                    None => {
                        x.empty("w:p", &[]);
                    }
                }
                x.close("w:tc");
                c += span;
            }
            x.close("w:tr");
        }
        x.close("w:tbl");
    }
}

/// Whether the blocks end in something that writes no paragraph last: an
/// empty list or quote, or a list whose last item ends in a table.
fn ends_without_paragraph(blocks: &[Block]) -> bool {
    match blocks.last() {
        None | Some(Block::Table(_) | Block::Pagebreak | Block::Colbreak | Block::Toc(_)) => true,
        Some(Block::List(l)) => l
            .items
            .last()
            .is_none_or(|i| !i.0.is_empty() && ends_without_paragraph(&i.0)),
        Some(Block::Enum(e)) => e
            .items
            .last()
            .is_none_or(|i| !i.0.is_empty() && ends_without_paragraph(&i.0)),
        Some(Block::Quote(q)) => q.attribution.is_none() && ends_without_paragraph(&q.content.0),
        Some(Block::Section(s)) => ends_without_paragraph(&s.content.0),
        Some(_) => false,
    }
}

/// An empty paragraph one point high.
fn tiny_par(x: &mut Xml) {
    x.open("w:p", &[]).open("w:pPr", &[]);
    x.empty(
        "w:spacing",
        &[
            ("w:before", "0"),
            ("w:after", "0"),
            ("w:line", "20"),
            ("w:lineRule", "exact"),
        ],
    );
    x.close("w:pPr").close("w:p");
}

fn cell_margins(x: &mut Xml, inset: Sides<Size>) {
    for (name, v) in [
        ("w:top", inset.top),
        ("w:left", inset.left),
        ("w:bottom", inset.bottom),
        ("w:right", inset.right),
    ] {
        x.empty(
            name,
            &[("w:w", &v.0.twips().to_string()), ("w:type", "dxa")],
        );
    }
}

/// The width of each column in twips, and the width of the table if it is
/// fixed. Without one, Word fits the table to its content.
pub fn column_widths(t: &Table, ncols: usize, avail: i32) -> (Vec<i32>, Option<i32>) {
    let avail = avail.clamp(720, 31_680);
    let mut specs: Vec<Width> = t.columns.as_ref().map(|c| c.0.clone()).unwrap_or_default();
    specs.resize(ncols, Width::Auto);
    let flexible = specs
        .iter()
        .any(|w| matches!(w, Width::Auto | Width::Fraction(_)));
    let fixed_sum = |base: i32| -> i32 {
        specs
            .iter()
            .map(|w| match w {
                Width::Fixed(l) => l.twips(),
                Width::Ratio(r) => (f64::from(base) * r).round() as i32,
                _ => 0,
            })
            .sum()
    };
    let table_width = match t.width {
        Some(Width::Auto) => None,
        Some(Width::Fixed(l)) => Some(l.twips()),
        Some(Width::Ratio(r)) => Some((f64::from(avail) * r).round() as i32),
        Some(Width::Fraction(_)) => Some(avail),
        None if flexible => Some(avail),
        None => Some(fixed_sum(avail)),
    };
    let base = table_width
        .unwrap_or(avail)
        .clamp(ncols as i32 * 100, 31_680);
    let rest = (base - fixed_sum(base)).max(0);
    let shares: f64 = specs
        .iter()
        .map(|w| match w {
            Width::Auto => 1.0,
            Width::Fraction(f) => *f,
            _ => 0.0,
        })
        .sum();
    let mut widths: Vec<i32> = specs
        .iter()
        .map(|w| {
            let v = match w {
                Width::Fixed(l) => l.twips(),
                Width::Ratio(r) => (f64::from(base) * r).round() as i32,
                Width::Auto if shares > 0.0 => (f64::from(rest) / shares).round() as i32,
                Width::Fraction(f) if shares > 0.0 => (f64::from(rest) * f / shares).round() as i32,
                _ => 0,
            };
            v.max(100)
        })
        .collect();
    // Never wider than Word can show.
    let total: i64 = widths.iter().map(|w| i64::from(*w)).sum();
    if total > 31_680 {
        for w in &mut widths {
            *w = ((i64::from(*w) * 31_680 / total) as i32).max(20);
        }
    }
    // Rounding must not make the columns miss the width of the table.
    if let (Some(_), true) = (table_width, total <= 31_680) {
        let sum: i32 = widths.iter().sum();
        let flexible = specs
            .iter()
            .rposition(|w| matches!(w, Width::Auto | Width::Fraction(_)));
        if let Some(i) = flexible
            && (base - sum).abs() <= ncols as i32
            && widths[i] + base - sum >= 100
        {
            widths[i] += base - sum;
        }
    }
    let table_width = table_width.map(|_| widths.iter().sum());
    (widths, table_width)
}

/// Writes text as runs. Line breaks and tabs in the text become the
/// elements Word has for them.
pub fn run_text(
    x: &mut Xml,
    text: &str,
    props: &TextProps,
    extra: RunExtra,
    theme: &crate::model::Theme,
) {
    if text.is_empty() {
        return;
    }
    x.open("w:r", &[]);
    rpr(x, props, extra, theme);
    let mut piece = String::new();
    let flush = |x: &mut Xml, piece: &mut String| {
        if !piece.is_empty() {
            x.leaf("w:t", &[("xml:space", "preserve")], piece);
            piece.clear();
        }
    };
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    flush(x, &mut piece);
                    x.empty("w:br", &[]);
                }
            }
            '\n' => {
                flush(x, &mut piece);
                x.empty("w:br", &[]);
            }
            '\t' => {
                flush(x, &mut piece);
                x.empty("w:tab", &[]);
            }
            c => piece.push(c),
        }
    }
    flush(x, &mut piece);
    x.close("w:r");
}

/// Writes a field whose value Word works out, with a value to show until
/// it does.
pub fn simple_field(
    x: &mut Xml,
    code: &str,
    shown: &str,
    props: &TextProps,
    extra: RunExtra,
    theme: &crate::model::Theme,
) {
    x.open("w:fldSimple", &[("w:instr", &format!(" {code} "))]);
    x.open("w:r", &[]);
    rpr(x, props, extra, theme);
    x.leaf("w:t", &[], shown);
    x.close("w:r").close("w:fldSimple");
}

/// The direction of a paragraph, for callers outside this module.
pub fn is_rtl(text: &TextProps) -> bool {
    text.dir == Some(Dir::Rtl)
}
