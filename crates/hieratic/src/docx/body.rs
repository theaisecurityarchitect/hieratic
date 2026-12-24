//! Writes the content of a document: paragraphs, lists, tables and the
//! sections they stand in.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash as _, Hasher as _};

use crate::counts::{Counting, Lists};
use crate::docx::lists::{Abstract, DEFAULT_BULLETS, Level, Marker, Numbering};
use crate::docx::math::Formulas;
use crate::docx::props::{ParExtra, RunExtra, border, ppr, rpr, shading};
use crate::docx::styles::{HEADING_NUM_ID, Styles};
use crate::docx::{Rels, rel};
use crate::finer::{Highlight, Strike, Underline};
use crate::model::{
    Block, Case, Cell, Code, Divider, Document, Equation, Figure, Heading, Inl, Inline, Leader,
    Link, PageSetup, Par, ParProps, Quote, Row, Script, Slot, Space, Table, TextProps, Toc,
    Watermark,
};
use crate::numbering::Pattern;
use crate::registers::{LEVEL, NEW};
use crate::values::{Color, Dir, HAlign, Length, Line, LineSpacing, Sides, Size, Stroke, Width};
use crate::xml::Xml;

mod index;
pub mod literature;
mod round;
mod shapes;
mod tally;

pub use shapes::{WPC, WPG, WPS};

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
    /// The size of the text of the note the blocks are in. Paragraphs take
    /// it from the style of the note; lists and tables have styles of
    /// their own and are told.
    pub note_size: Option<Size>,
    /// Whether paragraphs stay on the page of what follows: the content of
    /// a figure with its caption below.
    pub sticky: bool,
    /// The bullets of the levels of the list around, for lists inside it
    /// that name none.
    pub markers: Vec<String>,
    /// Tab stops for paragraphs that have none of their own, for headers
    /// and footers of sections whose width differs from the document's.
    pub tabs: Option<Vec<crate::model::TabStop>>,
    /// Whether the last paragraph keeps no space below it: the text of a
    /// shape, which would not stand in the middle otherwise.
    pub flush_end: bool,
    /// In a cell whose width is fixed: the style of its table.
    pub cell: Option<String>,
    /// The space that what is around wants above the first of the blocks
    /// and below the last.
    pub edge: Edge,
}

/// The space above the first and below the last of some blocks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Edge {
    pub above: Option<Size>,
    pub below: Option<Size>,
    /// Whether the last block stays on the page of what follows.
    pub keep: bool,
}

impl Edge {
    /// The part that counts for one of the blocks.
    fn at(self, first: bool, last: bool) -> Self {
        Self {
            above: self.above.filter(|_| first),
            below: self.below.filter(|_| last),
            keep: self.keep && last,
        }
    }

    /// What an element says itself, together with what is around it.
    fn with(self, above: Option<Size>, below: Option<Size>) -> Self {
        Self {
            above: larger(self.above, above),
            below: larger(self.below, below),
            ..self
        }
    }
}

/// The larger of two spaces, where both are given.
fn larger(a: Option<Size>, b: Option<Size>) -> Option<Size> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.0.0 > a.0.0 { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// A number that Word counts, such as that of a figure.
#[derive(Debug, Clone)]
struct Number {
    /// The sequence it is counted in.
    seq: String,
    /// As it is shown, without the number of a heading.
    shown: String,
    /// The switch for its format in a field, if fields know it.
    switch: Option<&'static str>,
    /// The number of a heading before it: the code of its field, and what
    /// it shows.
    chapter: Option<(String, String)>,
    /// The level of headings it begins anew with.
    within: u8,
    /// Where Word would count on from another number.
    set: Option<u32>,
    /// Whether it shows the number again without counting on.
    repeats: bool,
}

impl Number {
    /// The whole number.
    fn whole(&self) -> String {
        match &self.chapter {
            Some((_, chapter)) => format!("{chapter}.{}", self.shown),
            None => self.shown.clone(),
        }
    }
}

/// On the parts of the number of a heading in a caption that goes into a file:
/// how many levels there may be. What they are is known once all of the file
/// is changed.
pub(crate) const WITHIN: &str = "hieratic:within";

/// Counts headings, and the captions within them.
#[derive(Default)]
struct Chapters {
    /// The numbers of the headings that the place is under, by level, and
    /// the bookmark at each.
    under: [Option<(String, Option<String>)>; 9],
    /// The number of the last heading of each level; `None` inside for one
    /// without a number. Word looks back for it.
    last: [Option<Option<String>>; 9],
    /// How many numbered headings came up to each level.
    begun: [u32; 9],
    /// The same for all headings, as Word counts.
    seen: [u32; 9],
    /// What each sequence has counted to.
    sequences: BTreeMap<String, Sequence>,
}

/// Where a sequence stands.
#[derive(Default)]
struct Sequence {
    count: u32,
    /// What Word would have counted to.
    word: u32,
    /// The headings there were at its last number.
    begun: [u32; 9],
    seen: [u32; 9],
}

impl Chapters {
    /// A heading of Word, with its number alone if it has one.
    fn heading(&mut self, level: usize, number: Option<String>, mark: Option<String>) {
        let at = level - 1;
        for n in &mut self.seen[at..] {
            *n += 1;
        }
        self.last[at] = Some(number.clone());
        if let Some(number) = number {
            for n in &mut self.begun[at..] {
                *n += 1;
            }
            for lower in &mut self.under[at..] {
                *lower = None;
            }
            self.under[at] = Some((number, mark));
        }
    }

    /// Counts the next number of a sequence.
    fn next(&mut self, seq: &str, counter: crate::numbering::Counter, within: u8) -> Number {
        self.step(seq, counter, within, &tally::Step::On(1))
    }

    /// Goes on in a sequence.
    fn step(
        &mut self,
        seq: &str,
        counter: crate::numbering::Counter,
        within: u8,
        step: &tally::Step,
    ) -> Number {
        let of = self.sequences.entry(seq.to_owned()).or_default();
        let mut set = None;
        let repeats = matches!(step, tally::Step::Stay);
        if within > 0 && !repeats {
            let at = usize::from(within.min(9)) - 1;
            if of.begun[at] != self.begun[at] {
                of.count = 0;
            }
            if of.seen[at] != self.seen[at] {
                of.word = 0;
            }
        }
        if step.count(of) {
            of.begun = self.begun;
            of.seen = self.seen;
            of.word += 1;
            if of.word != of.count {
                of.word = of.count;
                set = Some(of.count);
            }
        }
        let shown = counter.format(of.count);
        let chapter = (1..=usize::from(within.min(9))).rev().find_map(|level| {
            let (number, mark) = self.under[level - 1].clone()?;
            let found = self.last[level - 1].as_ref();
            let code = match (found, mark) {
                // Word finds the heading itself.
                (Some(Some(last)), _) if *last == number => format!("STYLEREF {level} \\s"),
                (_, Some(mark)) => format!("REF {mark} \\w \\t"),
                _ => format!("STYLEREF {level} \\s"),
            };
            Some((code, number))
        });
        Number {
            seq: seq.to_owned(),
            shown,
            switch: counter.switch(),
            chapter,
            within,
            set,
            repeats,
        }
    }
}

/// The room of the section being written, in twips.
#[derive(Debug, Clone, Copy)]
struct SectionRoom {
    /// The width of a column.
    column: i32,
    /// The width between the margins.
    text: i32,
    /// The height between the margins.
    height: i32,
    /// The width and the height of the paper.
    paper: (i32, i32),
    /// Whether its lines are numbered.
    numbered: bool,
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

/// What a label points at.
#[derive(Debug, Clone)]
enum Target {
    /// A heading, with its number if it has one, and its text.
    Heading(Option<String>, String),
    /// A figure: its name and number, such as "Figure 3", the number alone
    /// and the bookmark at that.
    Figure(String, String, Option<String>),
    /// An equation: the word before its number, and the number.
    Equation(String, String),
    /// A figure without a number: the text of its caption.
    Caption(String),
    /// A paragraph, with its text.
    Text(String),
    /// A bookmark of the file that the content goes into, with its words.
    Mark(String),
    /// Anything else, such as a table: a place without text of its own.
    Other,
}

/// What stands for a page as long as nobody knows it, where what is meant has
/// no name either.
const UNKNOWN: &str = "…";

impl Target {
    /// What it is called, to stand in for its page.
    fn name(&self) -> String {
        let name = match self {
            Self::Heading(_, text) | Self::Figure(text, ..) => text.clone(),
            Self::Caption(text) | Self::Mark(text) => text.clone(),
            Self::Equation(word, number) if word.is_empty() => number.clone(),
            Self::Equation(word, number) => format!("{word}\u{a0}{number}"),
            // A whole paragraph is no name.
            Self::Text(_) | Self::Other => String::new(),
        };
        if name.trim().is_empty() {
            UNKNOWN.to_owned()
        } else {
            name
        }
    }
}

/// The start of a text, for the value a field shows until Word works it
/// out: long enough to read, short enough that many fields cost little.
fn brief(text: &str) -> String {
    const MOST: usize = 500;
    match text.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// What is known about a figure before it is written.
#[derive(Debug, Clone)]
struct FigureInfo {
    /// The word before the number.
    supplement: String,
    /// The number, if the figure has one.
    number: Option<Number>,
    /// The bookmark at the number alone, if something refers to it.
    number_mark: Option<String>,
    /// The bookmark at the caption, for lists of figures. A caption
    /// without a number is in no list, as in Word, nor is one that wants
    /// to be in none.
    bookmark: Option<String>,
}

/// One caption, for lists of figures.
#[derive(Debug, Clone)]
struct FigureEntry {
    seq: String,
    text: String,
    bookmark: String,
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

/// A picture file stored in the document.
pub struct Media {
    /// The name of the part below `word/`, such as `media/image1.png`.
    pub name: String,
    /// The bytes.
    pub data: std::sync::Arc<[u8]>,
    /// The format.
    pub format: crate::picture::Format,
}

/// The footnotes or the endnotes of a document.
#[derive(Default)]
pub struct Notes {
    /// The content of each note, as XML.
    pub items: Vec<String>,
    /// The relationships of the part, for links in notes.
    pub rels: Rels,
}

/// A comment, ready to be stored. Its number is its place in the list.
#[derive(Debug, Clone)]
pub struct CommentOut {
    /// Who wrote it.
    pub author: String,
    /// The initials of the author.
    pub initials: String,
    /// When, if a date was given.
    pub date: Option<String>,
    /// What it says, as the runs of a paragraph.
    pub runs: String,
    /// The comment this one answers.
    pub parent: Option<usize>,
    /// Whether the matter is settled.
    pub done: bool,
}

/// Writes the content of one document.
pub struct Body<'a> {
    /// Draws the fills that Word does not know.
    painter: crate::paint::Painter,
    /// The comments, in the order of their numbers.
    pub comments: Vec<CommentOut>,
    /// The footnotes.
    pub footnotes: Notes,
    /// The endnotes.
    pub endnotes: Notes,
    /// The mark a note still has to show at its start.
    note_mark: Option<&'static str>,
    doc: &'a Document,
    /// The styles of the document.
    pub styles: Styles,
    /// The numbering definitions used.
    pub numbering: Numbering,
    /// Headers and footers.
    pub extras: Vec<Extra>,
    /// The headers and footers by a sum of their text: the place of each and
    /// its number.
    extra_cache: HashMap<u64, Vec<(usize, usize)>>,
    /// Whether a place that fills the line is an ordinary tab, for which the
    /// paragraph has a stop.
    tabbed: bool,
    bookmarks: BTreeMap<String, String>,
    next_id: u32,
    toc: Vec<TocEntry>,
    targets: BTreeMap<String, Target>,
    figure_info: BTreeMap<*const Figure, FigureInfo>,
    /// The numbers of the equations, and how their fields write them.
    equations: BTreeMap<*const Equation, Number>,
    /// The numbers of the lines of those that number each.
    equation_lines: BTreeMap<*const Equation, Vec<Option<Number>>>,
    /// The counters, with their numbers.
    counters: HashMap<*const crate::tally::Counter, tally::Counted>,
    /// The bookmarks at the last counters of a name.
    last_counters: HashMap<*const crate::tally::Counter, String>,
    /// The text of the last mark of each name.
    marked_texts: BTreeMap<String, String>,
    figures: Vec<FigureEntry>,
    heading_marks: BTreeMap<*const Heading, String>,
    heading_pattern: Option<Pattern>,
    /// The heading styles that the template numbers.
    numbered_styles: BTreeSet<String>,
    page_break: bool,
    col_break: bool,
    after_table: Option<After>,
    /// Whether nothing stands behind the last table but paragraphs that
    /// were added or taken out: one day they may be gone.
    bare: bool,
    /// The colour of the cell that is being written.
    ground: Option<Color>,
    /// The moment at which writing gives up.
    pub deadline: Option<std::time::Instant>,
    /// Whether writing gave up because it took too long.
    pub timed_out: bool,
    /// The most bytes the parts may have together, before compression.
    pub max_bytes: usize,
    /// Whether writing gave up because the parts grew too large.
    pub too_large: bool,
    /// The bytes of the parts that are finished: headers, footers, notes.
    stored_bytes: usize,
    written: usize,
    next_check: usize,
    /// The length of the part being written at which its size is looked
    /// at again.
    next_len: usize,
    header_count: usize,
    footer_count: usize,
    /// Whether any section has headers for even pages.
    pub even_headers: bool,
    /// The pictures of the template that parts of the file point at, by
    /// their place in the list of the template.
    pub of_template: OfTemplate,
    /// Whether any section has a watermark or a background. A section without a header
    /// takes over that of the section before it, so once a watermark
    /// hangs on a header every section says which header it has.
    marked: bool,
    /// The picture files, each stored once.
    pub media: Vec<Media>,
    /// The charts, each with the workbook that holds its numbers.
    pub charts: Vec<(String, Vec<u8>)>,
    /// The sunbursts and treemaps, with all that belongs to them.
    pub trees: kheru_ooxml::opc::Package,
    /// Whether a header or a footer is being written.
    in_extra: bool,
    /// Why a chart could not be written.
    pub chart_fault: Option<String>,
    /// What the sunbursts and treemaps hold, and the names of their parts.
    tree_parts: Vec<(String, String)>,
    /// Where a picture is in `media`: by the place of its bytes in
    /// memory, which is quick, and by the bytes themselves.
    /// The room of the section being written.
    section: SectionRoom,
    /// Whether the lines of some sections are numbered, but not of all.
    /// LibreOffice then counts all of them, unless a paragraph says that
    /// its lines do not count.
    lines_in_part: bool,
    /// Whether the paragraph written next keeps no space below it.
    no_gap: bool,
    /// The levels of the list styles.
    list_styles: BTreeMap<String, Abstract>,
    /// The lists that have one inside their present entry already. The
    /// next one there would count on.
    sublists: BTreeSet<(u32, u8)>,
    /// How many lists are being written, one in another.
    open_lists: usize,
    /// Which headers and footers a section had so far: usual, first and
    /// even, headers before footers.
    margins_seen: [bool; 6],
    /// Whether the text of a link is being written: it holds no other.
    in_link: bool,
    /// Whether citations lead to their entry in the list.
    lists_works: bool,
    /// The frame of the large first letter being written.
    frame: Option<(u32, bool, i32)>,
    // The place of bytes in memory names them only while they are kept:
    // every entry of `media` holds on to its bytes, and the document that
    // holds the rest outlives this writer.
    media_by_place: BTreeMap<usize, usize>,
    media_by_content: BTreeMap<std::sync::Arc<[u8]>, usize>,
    /// A bitmap of one clear pixel, for an SVG that brings no fallback.
    clear_pixel: Option<std::sync::Arc<[u8]>>,
    /// What the lines of the drawing being written hold on to.
    marks: shapes::Marks,
    /// The width of the paragraph being written, in twips.
    avail: i32,
    /// Whether the next paragraph carries the mark of an entry of a list.
    lead: bool,
    /// The look the next paragraph had before a tracked change, and the
    /// style it had if none is named.
    was: Option<(crate::track::ParWas, Option<String>)>,
    /// The words that empty controls show, each once.
    pub hints: Vec<String>,
    hint_places: BTreeMap<String, usize>,
}

/// The elements of a page setup in which a section of new content says
/// something of its own.
fn own_names(page: &PageSetup) -> String {
    let says = [
        (
            "w:pgSz",
            page.paper.is_some()
                || page.width.is_some()
                || page.height.is_some()
                || page.landscape.is_some(),
        ),
        (
            "w:pgMar",
            page.margin.is_some()
                || page.gutter.is_some()
                || page.header_ascent.is_some()
                || page.footer_descent.is_some()
                || page.header_distance.is_some()
                || page.footer_distance.is_some(),
        ),
        ("w:pgBorders", page.stroke.is_some()),
        ("w:lnNumType", page.line_numbers.is_some()),
        (
            "w:pgNumType",
            page.numbering.is_some() || page.number_start.is_some(),
        ),
        (
            "w:cols",
            page.columns.is_some() || page.column_gutter.is_some() || page.column_rule.is_some(),
        ),
        ("w:vAlign", page.valign.is_some()),
        ("w:type", page.start.is_some()),
        (
            "w:titlePg",
            page.first_header.is_some() || page.first_footer.is_some(),
        ),
    ];
    let names: Vec<&str> = says.iter().filter(|(_, on)| *on).map(|(n, _)| *n).collect();
    names.join(" ")
}

/// What a document is written from, one after the other.
enum Piece<'d> {
    /// Blocks beside one another.
    Blocks(&'d [Block]),
    /// A section, which begins and ends pages of its own.
    Section(&'d crate::model::Section),
    /// The start of a control that holds sections.
    Control(&'d crate::control::BlockControl),
    /// Its end.
    End,
}

/// Cuts content at its sections, also those in controls.
fn cut<'d>(blocks: &'d [Block], out: &mut Vec<Piece<'d>>) {
    let mut start = 0;
    let mut until = |i: usize, out: &mut Vec<Piece<'d>>| {
        if start < i {
            out.push(Piece::Blocks(&blocks[start..i]));
        }
        start = i + 1;
    };
    for (i, block) in blocks.iter().enumerate() {
        match block {
            Block::Section(s) => {
                until(i, out);
                out.push(Piece::Section(s));
            }
            Block::Control(c) if c.has_sections() => {
                until(i, out);
                out.push(Piece::Control(c));
                cut(&c.content.0, out);
                out.push(Piece::End);
            }
            _ => {}
        }
    }
    until(blocks.len(), out);
}

/// Visits all blocks, those in lists, tables, notes and shapes too.
pub(crate) fn walk<'d>(blocks: &'d [Block], f: &mut impl FnMut(&'d Block)) {
    for block in blocks {
        f(block);
        match block {
            Block::Par(p) => walk_notes(&p.text.0, f),
            Block::Heading(h) => walk_notes(&h.text.0, f),
            Block::Section(s) => walk(&s.content.0, f),
            Block::Bibliography(b) => {
                if let Some(title) = &b.title {
                    walk(std::slice::from_ref(title), f);
                }
            }
            Block::Quote(q) => {
                walk(&q.content.0, f);
                if let Some(a) = &q.attribution {
                    walk_notes(&a.0, f);
                }
            }
            Block::Figure(g) => {
                walk(&g.content.0, f);
                if let Some(c) = &g.caption {
                    walk_notes(&c.0, f);
                }
            }
            Block::Control(c) => c.parts().for_each(|p| walk(&p.0, f)),
            // What was taken out is not counted and not listed any more.
            Block::Change(c) if !c.deleted => walk(&c.content.0, f),
            Block::List(l) => l.items.iter().for_each(|i| walk(&i.0, f)),
            Block::Enum(e) => e.items.iter().for_each(|i| walk(&i.0, f)),
            Block::Terms(t) => t.items.iter().for_each(|i| walk(&i.0, f)),
            Block::Table(t) => {
                let there = |r: &&crate::model::Row| r.change.as_ref().is_none_or(|c| !c.deleted);
                for row in t.all_rows().filter(there) {
                    for cell in &row.cells {
                        walk(&cell.0.content.0, f);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Visits the blocks of the notes and the shapes in a line of text.
fn walk_notes<'d>(items: &'d [Inl], f: &mut impl FnMut(&'d Block)) {
    for item in items {
        match item {
            Inl::Span(s) => walk_notes(&s.text.0, f),
            Inl::Link(l) => walk_notes(&l.text.0, f),
            Inl::Comment(c) => walk_notes(&c.text.0, f),
            Inl::Footnote(n) | Inl::Endnote(n) => walk(&n.content.0, f),
            Inl::Shape(s) => walk(&s.spec.content.0, f),
            Inl::Group(g) => walk_group(g, f),
            _ => {}
        }
    }
}

/// Visits the blocks in the shapes of a group.
fn walk_group<'d>(group: &'d crate::shape::Group, f: &mut impl FnMut(&'d Block)) {
    use crate::shape::Part;
    // Not by calling itself with ever new kinds of `f`.
    let mut open = vec![group.spec.elements.0.iter()];
    while let Some(parts) = open.last_mut() {
        match parts.next() {
            Some(Part::Shape(s)) => walk(&s.spec.content.0, f),
            Some(Part::Group(g)) => open.push(g.spec.elements.0.iter()),
            Some(Part::Picture(_)) => {}
            None => {
                open.pop();
            }
        }
    }
}

/// The element around a piece of content for an existing file. It is never
/// in a file that is handed out.
pub(crate) const PIECE: &str = "w:piece";

/// Gives out bookmark names Word accepts, each once.
#[derive(Default)]
struct BookmarkNames {
    taken: std::collections::BTreeSet<String>,
    /// The last number tried for each name, so that many labels that
    /// start alike do not start counting at one again each time.
    next: BTreeMap<String, u32>,
}

impl BookmarkNames {
    /// A bookmark name made from a label: letters, digits and
    /// underscores, a letter first, at most 40 characters.
    fn name(&mut self, label: &str) -> String {
        let mut base: String = label
            .chars()
            .map(|c| {
                if crate::model::is_name_char(c) {
                    c
                } else {
                    '_'
                }
            })
            .take(30)
            .collect();
        if !base.chars().next().is_some_and(char::is_alphabetic) {
            base.insert(0, 'b');
        }
        // Word tells bookmarks apart without regard to case.
        let lower = base.to_lowercase();
        if self.taken.insert(lower.clone()) {
            return base;
        }
        let n = self.next.entry(lower).or_insert(1);
        loop {
            *n += 1;
            let name = format!("{base}_{n}");
            if self.taken.insert(name.to_lowercase()) {
                return name;
            }
        }
    }
}

impl<'a> Body<'a> {
    /// Prepares the writer: styles, bookmarks and the entries of tables of
    /// contents.
    pub fn new(doc: &'a Document, deadline: Option<std::time::Instant>) -> Self {
        let mut styles = Styles::new(doc);
        let heading_pattern = doc
            .styles
            .get("heading")
            .and_then(|s| s.numbering.as_deref())
            .and_then(|p| Pattern::parse(p).ok());
        // A template, or the file that is changed, can number them as well.
        let lists = doc
            .template()
            .filter(|_| heading_pattern.is_none())
            .map(|t| Lists::of(t.numbering.as_ref(), t.styles.as_ref()))
            .unwrap_or_default();
        let mut counting = Counting::new(&lists);
        let mut numbering = Numbering::default();
        // The lists of a template keep their numbers.
        numbering.base = doc
            .template()
            .and_then(|t| t.numbering.as_ref().map(|_| t.numbering_top));
        if let Some(pattern) = &heading_pattern {
            let mut def = Abstract::default();
            for (l, level) in def.levels.iter_mut().enumerate() {
                *level = Some(Level {
                    marker: Marker::Number(pattern.clone(), true, 1),
                    at: 0,
                    body: 0,
                    style: Some(format!("Heading{}", l + 1)),
                    space_after: true,
                    to_the_left: false,
                    look: TextProps::default(),
                    raw: None,
                });
            }
            let id = numbering.add(def);
            debug_assert!(id == HEADING_NUM_ID || doc.template().is_some());
        }
        // Every list style stands for a list of its own.
        let mut list_styles = BTreeMap::new();
        for (name, style) in &doc.styles {
            if style.kind == Some(crate::model::StyleKind::List) {
                let def = styled_list(style, styles.id(name));
                let id = numbering.add(def.clone());
                styles.set_list(name, id);
                list_styles.insert(name.clone(), def);
            }
        }
        for (name, list) in doc.template().iter().flat_map(|t| &t.lists) {
            let def = crate::docx::lists::of_template(list);
            list_styles.entry(name.clone()).or_insert(def);
        }
        let mut bookmarks = BTreeMap::new();
        let mut names = BookmarkNames::default();
        let mut timed_out = false;
        let mut seen = 0usize;
        let mut toc = Vec::new();
        let mut heading_marks = BTreeMap::new();
        let mut counters = [0u32; 9];
        let mut targets = BTreeMap::new();
        let mut figure_info = BTreeMap::new();
        let mut equations = BTreeMap::new();
        let mut equation_lines = BTreeMap::new();
        let mut figures: Vec<FigureEntry> = Vec::new();
        let mut chapters = Chapters::default();
        let within = |own: Option<crate::model::Within>, style: &str| {
            own.or_else(|| doc.styles.get(style)?.within)
                .map_or(0, |w| w.0)
        };
        let lang = doc.props.lang.as_ref().map(|l| l.0.as_str());
        let counted: std::cell::RefCell<HashMap<*const crate::tally::Counter, tally::Counted>> =
            std::cell::RefCell::default();
        // The counters that count, in their order.
        let mut in_order: Vec<&crate::tally::Counter> = Vec::new();
        let mut totals: Vec<&crate::tally::Counter> = Vec::new();
        let cite_words = |aside: crate::model::Aside, out: &mut String| match aside {
            crate::model::Aside::Cited(c) => literature::words(doc, c, out),
            crate::model::Aside::Counter(c) => {
                if let Some(found) = counted.borrow().get(&std::ptr::from_ref(c)) {
                    out.push_str(&found.shown);
                }
            }
        };
        for (label, text) in &doc.derived.marks {
            bookmarks.insert(label.clone(), label.clone());
            targets.insert(label.clone(), Target::Mark(brief(text)));
        }
        walk(&doc.content.0, &mut |block| {
            let label = match block {
                Block::Par(p) => p.label.as_ref(),
                Block::Heading(h) => h.label.as_ref(),
                Block::Table(t) => t.label.as_ref(),
                Block::Figure(g) => g.label.as_ref(),
                Block::Equation(e, _) => e.label.as_ref(),
                _ => None,
            };
            // This pass is work as well: it looks at the clock.
            seen += 1;
            if seen.is_multiple_of(1024)
                && let Some(deadline) = deadline
            {
                timed_out |= std::time::Instant::now() >= deadline;
            }
            if timed_out {
                return;
            }
            let mut count = |text: &'a crate::model::Inline| {
                let mut inside = Vec::new();
                crate::tally::counters(&text.0, &mut inside);
                for c in inside {
                    if c.total {
                        totals.push(c);
                        continue;
                    }
                    let Some(found) = chapters.tally(c, lang) else {
                        continue;
                    };
                    in_order.push(c);
                    if let Some(label) = &c.label {
                        bookmarks.insert(label.0.clone(), names.name(&label.0));
                        let word = c.supplement.clone().unwrap_or_default();
                        let number = if c.hidden {
                            String::new()
                        } else {
                            found.shown.clone()
                        };
                        targets.insert(label.0.clone(), Target::Equation(word, number));
                    }
                    counted.borrow_mut().insert(std::ptr::from_ref(c), found);
                }
            };
            match block {
                Block::Par(p) => count(&p.text),
                Block::Heading(h) => count(&h.text),
                Block::Figure(g) => g.caption.iter().for_each(&mut count),
                Block::Quote(q) => q.attribution.iter().for_each(&mut count),
                _ => {}
            }
            if let Some(label) = label {
                let name = names.name(&label.0);
                bookmarks.insert(label.0.clone(), name);
                let target = match block {
                    Block::Par(p) => Target::Text(brief(&p.text.plain_with(&cite_words))),
                    _ => Target::Other,
                };
                targets.insert(label.0.clone(), target);
            }
            if let Block::Figure(g) = block {
                let supplement = g.supplement(lang);
                let seq = crate::model::sequence_name(g.kind(), lang);
                let number = g
                    .number_format()
                    .map(|counter| chapters.next(&seq, counter, within(g.within, "figure")));
                let name = match &number {
                    Some(n) => format!("{supplement} {}", n.whole()),
                    None => supplement.clone(),
                };
                let number_mark = g
                    .label
                    .as_ref()
                    .filter(|l| number.is_some() && doc.derived.number_refs.contains(&l.0))
                    .map(|l| names.name(&format!("{}_n", l.0)));
                let caption = g
                    .caption
                    .as_ref()
                    .map(|c| brief(&c.plain_with(&cite_words)));
                // Word builds its lists from the numbers of the captions:
                // a caption without one is in no list.
                let bookmark = (number.is_some() && g.outlined).then(|| {
                    let bookmark = format!("_Toc{:09}", toc.len() + figures.len() + 1);
                    figures.push(FigureEntry {
                        seq: seq.clone(),
                        text: match &caption {
                            Some(c) => format!("{name}: {c}"),
                            None => name.clone(),
                        },
                        bookmark: bookmark.clone(),
                    });
                    bookmark
                });
                if let Some(label) = &g.label {
                    let target = match (&number, caption) {
                        (Some(n), _) => Target::Figure(name, n.whole(), number_mark.clone()),
                        (None, Some(caption)) => Target::Caption(caption),
                        (None, None) => Target::Other,
                    };
                    targets.insert(label.0.clone(), target);
                }
                figure_info.insert(
                    std::ptr::from_ref::<Figure>(g),
                    FigureInfo {
                        supplement,
                        number,
                        number_mark,
                        bookmark,
                    },
                );
            }
            if let Block::Equation(e, formula) = block
                && e.number_lines
            {
                let pattern = e.pattern().and_then(|p| Pattern::parse(p).ok());
                let seq = crate::model::sequence_name("equation", lang);
                let within = within(e.within, "equation");
                let mut numbers = Vec::with_capacity(formula.lines.len());
                for line in &formula.lines {
                    let number = match &pattern {
                        Some(p) if line.number && line.tag.is_none() => {
                            Some(chapters.next(&seq, p.counter(0), within))
                        }
                        _ => None,
                    };
                    if let Some(label) = &line.label {
                        bookmarks.insert(label.clone(), names.name(label));
                        let shown = match (&number, &line.tag) {
                            (Some(n), _) => Some(n.whole()),
                            (None, Some(tag)) => Some(tag.clone()),
                            (None, None) => None,
                        };
                        targets.insert(
                            label.clone(),
                            shown
                                .map_or(Target::Other, |n| Target::Equation(e.supplement(lang), n)),
                        );
                    }
                    numbers.push(number);
                }
                equation_lines.insert(std::ptr::from_ref::<Equation>(e), numbers);
            } else if let Block::Equation(e, _) = block
                && let Some(pattern) = e.pattern().and_then(|p| Pattern::parse(p).ok())
            {
                let seq = crate::model::sequence_name("equation", lang);
                let number = chapters.next(&seq, pattern.counter(0), within(e.within, "equation"));
                if let Some(label) = &e.label {
                    targets.insert(
                        label.0.clone(),
                        Target::Equation(e.supplement(lang), number.whole()),
                    );
                }
                equations.insert(std::ptr::from_ref::<Equation>(e), number);
            }
            if let Block::Heading(h) = block {
                let level = usize::from(h.level.clamp(1, 9));
                let usual = h.outlined && h.style.is_none();
                let (number, bare) = match &heading_pattern {
                    // A heading with a style of its own is not in the
                    // numbering of the heading styles.
                    Some(pattern) if h.numbered && usual => {
                        counters[level - 1] += 1;
                        for c in &mut counters[level..] {
                            *c = 0;
                        }
                        let counters = &counters[..level];
                        (
                            Some(pattern.display(counters)),
                            Some(pattern.bare(counters)),
                        )
                    }
                    None if h.numbered && usual => counting
                        .whole_and_bare(&Lists::in_style(&format!("Heading{level}")))
                        .unzip(),
                    _ => (None, None),
                };
                let mut title = h.text.plain_with(&cite_words);
                if h.props.case == Some(Case::Lower) {
                    title = title.to_lowercase();
                }
                let title = brief(&title);
                if let Some(label) = &h.label {
                    let target = Target::Heading(number.clone(), title.clone());
                    targets.insert(label.0.clone(), target);
                }
                let bookmark = h
                    .outlined
                    .then(|| format!("_Toc{:09}", toc.len() + figures.len() + 1));
                if usual {
                    chapters.heading(level, bare, bookmark.clone());
                }
                if let Some(bookmark) = bookmark {
                    heading_marks.insert(std::ptr::from_ref(h), bookmark.clone());
                    toc.push(TocEntry {
                        level: h.level,
                        number,
                        title,
                        bookmark,
                    });
                }
            }
        });
        let mut last_counters = HashMap::new();
        for c in totals {
            let Some(mut found) = chapters.tally(c, lang) else {
                continue;
            };
            // Word shows it by the last one that looks the same.
            let last = in_order.iter().rev().find(|o| o.name == c.name);
            if let Some(last) = last.filter(|o| {
                !o.hidden && (&o.numbering, o.level, o.within) == (&c.numbering, c.level, c.within)
            }) {
                let mark = last_counters
                    .entry(std::ptr::from_ref(*last))
                    .or_insert_with(|| names.name(&format!("{}_last", c.name)));
                found.last = Some(mark.clone());
            }
            counted.borrow_mut().insert(std::ptr::from_ref(c), found);
        }
        let counters_found = counted.take();
        let numbered_styles = (1..=9)
            .map(|l| format!("Heading{l}"))
            .filter(|style| lists.numbers(style))
            .collect();
        Self {
            painter: crate::paint::Painter::default(),
            lead: false,
            was: None,
            hints: Vec::new(),
            hint_places: BTreeMap::new(),
            footnotes: Notes::default(),
            endnotes: Notes::default(),
            note_mark: None,
            doc,
            styles,
            numbering,
            extras: Vec::new(),
            extra_cache: HashMap::new(),
            tabbed: false,
            bookmarks,
            next_id: 1,
            toc,
            targets,
            figure_info,
            equations,
            equation_lines,
            counters: counters_found,
            last_counters,
            marked_texts: BTreeMap::new(),
            figures,
            heading_marks,
            heading_pattern,
            numbered_styles,
            page_break: false,
            col_break: false,
            after_table: None,
            bare: false,
            ground: None,
            deadline,
            timed_out,
            max_bytes: usize::MAX,
            too_large: false,
            stored_bytes: 0,
            written: 0,
            next_check: 0,
            next_len: 0,
            header_count: 0,
            footer_count: 0,
            // Word switches odd and even pages on for the whole document.
            even_headers: std::iter::once(&doc.page)
                .chain(doc.sections().into_iter().map(|s| &s.page))
                .any(|p| p.even_header.is_some() || p.even_footer.is_some())
                || doc.template().is_some_and(|t| {
                    t.even_pages
                        && std::iter::once(doc.page.template_section)
                            .chain(doc.sections().into_iter().map(|s| s.page.template_section))
                            .flat_map(|n| t.section(n).margins.keys())
                            .any(|(_, pages)| *pages == crate::template::Pages::Even)
                }),
            of_template: OfTemplate::default(),
            marked: std::iter::once(&doc.page)
                .chain(doc.sections().into_iter().map(|s| &s.page))
                .any(|p| p.has_behind(doc.page.fill.as_ref())),
            media: Vec::new(),
            charts: Vec::new(),
            in_extra: false,
            chart_fault: None,
            trees: kheru_ooxml::opc::Package::new(),
            tree_parts: Vec::new(),
            comments: Vec::new(),
            section: section_room(&doc.page),
            lines_in_part: {
                let mut all = std::iter::once(&doc.page)
                    .chain(doc.sections().into_iter().map(|s| &s.page))
                    .map(numbers_lines);
                let first = all.next();
                doc.template().is_none() && all.any(|n| Some(n) != first)
            },
            no_gap: false,
            in_link: false,
            margins_seen: [false; 6],
            list_styles,
            sublists: BTreeSet::new(),
            open_lists: 0,
            lists_works: true,
            frame: None,
            media_by_place: BTreeMap::new(),
            media_by_content: BTreeMap::new(),
            clear_pixel: None,
            marks: shapes::Marks::new(),
            avail: doc.page.column_width(),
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
        if !doc.derived.pieces.is_empty() {
            self.pieces(x, rels);
            return;
        }
        // The content is cut into Word sections: runs of blocks outside a
        // "section" element use the page setup of the document.
        // Whether a section begins one of the template is kept with it.
        let mut parts: Vec<(PageSetup, Vec<Piece>, bool)> = Vec::new();
        let blocks = &doc.content.0;
        // Content that follows a section returns to the page setup of the
        // document, but not to its first page or its first page number.
        let resumed = doc.page.merged(&PageSetup::default());
        // After a cover the document begins.
        let cover = matches!(blocks.first(), Some(Block::Section(s)) if s.cover);
        let begins = usize::from(cover);
        let opening = || {
            let mut page = doc.page.clone();
            if cover {
                page.number_start.get_or_insert(1);
            }
            page
        };
        let mut pieces = Vec::new();
        cut(blocks, &mut pieces);
        // What belongs to the next section.
        let mut open: Vec<Piece> = Vec::new();
        let holds = |open: &[Piece]| open.iter().any(|p| matches!(p, Piece::Blocks(_)));
        for piece in pieces {
            let s = match piece {
                Piece::Section(s) => s,
                Piece::End if open.is_empty() && !parts.is_empty() => {
                    if let Some((_, part, _)) = parts.last_mut() {
                        part.push(Piece::End);
                    }
                    continue;
                }
                piece => {
                    open.push(piece);
                    continue;
                }
            };
            if holds(&open) {
                let setup = if parts.len() == begins {
                    opening()
                } else {
                    resumed.clone()
                };
                // Controls that begin in front of the section hold it.
                let last = open
                    .iter()
                    .rposition(|p| !matches!(p, Piece::Control(_)))
                    .map_or(0, |i| i + 1);
                let next = open.split_off(last);
                parts.push((setup, std::mem::replace(&mut open, next), false));
            }
            open.push(Piece::Blocks(&s.content.0));
            parts.push((
                if s.cover && s.page.template_section.is_some() {
                    doc.section_page(s)
                } else if s.cover {
                    cover_page(&doc.page, &s.page)
                } else if cover && parts.len() == begins {
                    // The document begins with this section.
                    let mut page = doc.section_page(s);
                    page.number_start = page.number_start.or(opening().number_start);
                    // One of the template has a first page of its own.
                    if s.page.template_section.is_none() {
                        page.first_header =
                            page.first_header.or_else(|| doc.page.first_header.clone());
                        page.first_footer =
                            page.first_footer.or_else(|| doc.page.first_footer.clone());
                    }
                    page
                } else {
                    doc.section_page(s)
                },
                std::mem::take(&mut open),
                s.page.template_section.is_some(),
            ));
        }
        if holds(&open) || parts.is_empty() {
            let setup = if parts.len() == begins {
                opening()
            } else {
                resumed
            };
            parts.push((setup, open, false));
        }
        let count = parts.len();
        for (i, (setup, pieces, named)) in parts.into_iter().enumerate() {
            let last = i + 1 == count;
            let sect = self.sect_pr(&setup, rels, i == begins || named, i == 0);
            self.section = section_room(&setup);
            let cx = BlockCx {
                avail: setup.column_width(),
                ..BlockCx::default()
            };
            let is_cover = cover && i == 0;
            if is_cover {
                x.open("w:sdt", &[]).open("w:sdtPr", &[]);
                x.val("w:id", self.id());
                x.open("w:docPartObj", &[])
                    .val("w:docPartGallery", "Cover Pages")
                    .empty("w:docPartUnique", &[])
                    .close("w:docPartObj");
                x.close("w:sdtPr").open("w:sdtContent", &[]);
            }
            let ends = pieces.iter().rposition(|p| matches!(p, Piece::Blocks(_)));
            // Whether what was written last ends in a paragraph.
            let mut whole = true;
            for (n, piece) in pieces.iter().enumerate() {
                match piece {
                    Piece::Control(c) => {
                        self.control_start(x, c, &cx);
                        whole = true;
                    }
                    Piece::End => {
                        self.flush_breaks(x);
                        // A control ends in a paragraph.
                        if !whole {
                            tiny_par(x);
                            whole = true;
                        }
                        x.close("w:sdtContent").close("w:sdt");
                    }
                    Piece::Blocks(blocks) if !last && ends == Some(n) => {
                        self.ended(x, rels, blocks, &cx, &sect);
                        whole = true;
                    }
                    Piece::Blocks(blocks) => {
                        self.blocks(x, rels, blocks, &cx, None);
                        self.flush_breaks(x);
                        whole = blocks.is_empty() || !ends_without_paragraph(blocks);
                    }
                    Piece::Section(_) => {}
                }
            }
            if is_cover {
                if last {
                    // Nothing follows the cover.
                    x.empty("w:p", &[]);
                }
                x.close("w:sdtContent").close("w:sdt");
            }
            if last {
                // Word wants a paragraph after a table at the end.
                if !whole {
                    tiny_par(x);
                }
                x.raw(&sect);
            }
        }
    }

    /// Writes the blocks at the end of a section, which ends in its last
    /// paragraph. If the last block is not a paragraph, a small empty one
    /// carries the mark.
    fn ended(&mut self, x: &mut Xml, rels: &mut Rels, blocks: &[Block], cx: &BlockCx, sect: &str) {
        if matches!(blocks.last(), Some(Block::Par(_) | Block::Heading(_))) {
            self.blocks(x, rels, blocks, cx, Some(sect));
            return;
        }
        self.blocks(x, rels, blocks, cx, None);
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
        x.raw(sect).close("w:pPr").close("w:p");
    }

    /// Writes the blocks of a piece, with the sections in it. How the pages
    /// around it look is known once it stands in the file.
    fn piece_blocks(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        blocks: &[Block],
        cx: &BlockCx,
        page: &PageSetup,
    ) {
        let mut pieces = Vec::new();
        cut(blocks, &mut pieces);
        // In front of the piece stands what the file has there.
        let (mut filled, mut whole) = (true, true);
        for piece in pieces {
            match piece {
                Piece::Blocks(blocks) => {
                    self.blocks(x, rels, blocks, cx, None);
                    self.flush_breaks(x);
                    whole = !ends_without_paragraph(blocks);
                    filled = true;
                }
                Piece::Control(c) => {
                    self.control_start(x, c, cx);
                    whole = true;
                }
                Piece::End => {
                    if !std::mem::replace(&mut whole, true) {
                        tiny_par(x);
                    }
                    x.close("w:sdtContent").close("w:sdt");
                }
                Piece::Section(s) => {
                    if filled {
                        let around = format!("<w:sectPr {}=\"1\"/>", crate::pages::AROUND);
                        self.ended(x, rels, &[], cx, &around);
                    }
                    let setup = page.merged(&s.page);
                    self.even_headers =
                        s.page.even_header.is_some() || s.page.even_footer.is_some();
                    self.marked = s.page.has_behind(None);
                    self.margins_seen = [false; 6];
                    let sect = self.sect_pr(&setup, rels, false, false);
                    let mark =
                        format!("<w:sectPr {}=\"{}\"", crate::pages::OWN, own_names(&s.page));
                    let sect = sect.replacen("<w:sectPr", &mark, 1);
                    let around = std::mem::replace(&mut self.section, section_room(&setup));
                    let inner = BlockCx {
                        avail: setup.column_width(),
                        ..cx.clone()
                    };
                    self.after_table = None;
                    self.bare = false;
                    self.ended(x, rels, &s.content.0, &inner, &sect);
                    self.section = around;
                    (filled, whole) = (false, true);
                }
            }
        }
    }

    /// Writes content that is to be put into an existing file, every piece
    /// in an element of its own.
    fn pieces(&mut self, x: &mut Xml, rels: &mut Rels) {
        let doc = self.doc;
        let mut start = 0;
        for (end, room) in &doc.derived.pieces {
            x.open(PIECE, &[]);
            self.section = section_room(&room.page);
            if let Some(width) = room.cell {
                (self.section.column, self.section.text) = (width, width);
            }
            let cx = BlockCx {
                style: room
                    .margin
                    .filter(|_| room.cell.is_none())
                    .map(|header| if header { "Header" } else { "Footer" }.to_owned()),
                avail: self.section.column,
                ..BlockCx::default()
            };
            let blocks = doc.content.0.get(start..*end).unwrap_or_default();
            self.bare = false;
            self.piece_blocks(x, rels, blocks, &cx, &room.page);
            // The text that follows in the file knows nothing of the
            // space a table wants below it.
            if let Some(After { space, .. }) = self.after_table.take() {
                self.space(
                    x,
                    &Space {
                        amount: Size(Length::pt(space)),
                        weak: false,
                    },
                );
            }
            x.close(PIECE);
            start = *end;
        }
    }

    /// Writes what lies behind the page, at the head of its header.
    fn background(&mut self, x: &mut Xml, rels: &mut Rels, setup: &PageSetup) {
        let in_file = !self.doc.derived.pieces.is_empty();
        let of_document = self.doc.page.fill.as_ref().filter(|_| !in_file);
        let paper = setup.own_fill(of_document).map(|fill| paper(fill, setup));
        let section = std::mem::replace(&mut self.section, section_room(setup));
        let cx = BlockCx {
            style: Some("Header".to_owned()),
            avail: setup.text_width(),
            ..BlockCx::default()
        };
        if let Some(paper) = paper {
            self.blocks(x, rels, &[paper], &cx, None);
        }
        for layer in setup.background.iter().chain(&setup.foreground) {
            self.blocks(x, rels, &layer.0.0, &cx, None);
        }
        self.section = section;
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
        let bare = std::mem::take(&mut self.bare);
        let mut behind = Xml::fragment();
        if header {
            self.background(&mut behind, &mut rels, setup);
        }
        let section = std::mem::replace(&mut self.section, section_room(setup));
        let inside = std::mem::replace(&mut self.in_extra, true);
        self.blocks(&mut inner, &mut rels, &content.0, &cx, None);
        self.in_extra = inside;
        self.after_table = after_table;
        self.bare = bare;
        (self.page_break, self.col_break) = breaks;
        let mark = match &setup.watermark {
            Some(mark) if header && *mark != Watermark::None => Some(mark),
            _ => None,
        };
        // A part ends with a paragraph. The one that carries a watermark
        // will do when there is nothing else.
        let alone = inner.is_empty() && (mark.is_some() || !behind.is_empty());
        if !alone && (inner.is_empty() || ends_without_paragraph(&content.0)) {
            inner.open("w:p", &[]).open("w:pPr", &[]);
            inner.val("w:pStyle", if header { "Header" } else { "Footer" });
            inner.close("w:pPr").close("w:p");
        }
        let root = if header { "w:hdr" } else { "w:ftr" };
        let mut x = Xml::new();
        x.open(root, crate::docx::NAMESPACES);
        x.raw(&behind.finish());
        if let Some(mark) = mark {
            self.watermark_par(&mut x, &mut rels, mark, setup, !inner.is_empty());
        }
        self.section = section;
        x.raw(&inner.finish());
        x.close(root);
        let part = self.steady(x.finish());
        self.store_extra(header, part, rels)
    }

    /// The paragraph of a header that a watermark hangs on. Next to other
    /// content (`tiny`) it takes next to no room.
    fn watermark_par(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        mark: &Watermark,
        setup: &PageSetup,
        tiny: bool,
    ) {
        x.open("w:p", &[]).open("w:pPr", &[]);
        x.val("w:pStyle", "Header");
        if tiny {
            x.empty(
                "w:spacing",
                &[
                    ("w:before", "0"),
                    ("w:after", "0"),
                    ("w:line", "20"),
                    ("w:lineRule", "exact"),
                ],
            );
        }
        x.close("w:pPr");
        match mark {
            Watermark::Picture(p) => {
                let section = std::mem::replace(&mut self.section, section_room(setup));
                let avail = std::mem::replace(&mut self.avail, setup.text_width());
                self.picture(x, rels, p);
                self.avail = avail;
                self.section = section;
            }
            Watermark::Text(t) => watermark_text(x, t, setup, self.doc),
            Watermark::None => {}
        }
        x.close("w:p");
    }

    /// A header or footer of the template, with the watermark of the
    /// section set into it.
    fn template_part(&mut self, index: usize, setup: &PageSetup) -> Option<usize> {
        let doc = self.doc;
        let template = doc.template()?;
        let margin = template.margins.get(index)?;
        // Every section can have a copy of its own.
        self.too_large |= self.stored_bytes.saturating_add(margin.xml.len()) > self.max_bytes;
        if self.too_large {
            return None;
        }
        let mut rels = Rels::of_template(template_links(
            &margin.links,
            template,
            "",
            &mut self.of_template,
        ));
        let mut xml = margin.xml.clone();
        if margin.header {
            let mut x = Xml::fragment();
            self.background(&mut x, &mut rels, setup);
            if let Some(mark) = setup.watermark.as_ref().filter(|m| **m != Watermark::None) {
                self.watermark_par(&mut x, &mut rels, mark, setup, true);
            }
            xml.insert_str(margin.body_at, &x.finish());
        }
        Some(self.store_extra(margin.header, xml, rels))
    }

    /// Keeps a header or footer for the file and gives its place. The same
    /// part is stored once.
    fn store_extra(&mut self, header: bool, mut xml: String, rels: Rels) -> usize {
        // Two parts with the same text may still point at different
        // addresses or pictures.
        let links = rels.write();
        let key = {
            let mut sum = std::hash::DefaultHasher::new();
            (header, &xml, &links).hash(&mut sum);
            sum.finish()
        };
        // Every watermark shape has a number of its own in the document.
        let numbered = |xml: &str, n: usize| xml.replace(WATERMARK_ID, &(2048 + n).to_string());
        for (i, n) in self.extra_cache.get(&key).into_iter().flatten() {
            let there = &self.extras[*i];
            if there.header == header
                && there.rels.write() == links
                && there.xml == numbered(&xml, *n)
            {
                return *i;
            }
        }
        let counter = if header {
            &mut self.header_count
        } else {
            &mut self.footer_count
        };
        *counter += 1;
        let n = *counter;
        xml = numbered(&xml, n);
        let name = format!("word/{}{n}.xml", if header { "header" } else { "footer" });
        self.stored_bytes = self.stored_bytes.saturating_add(xml.len());
        self.too_large |= self.stored_bytes > self.max_bytes;
        self.extras.push(Extra {
            name,
            xml,
            rels,
            header,
        });
        let place = (self.extras.len() - 1, n);
        self.extra_cache.entry(key).or_default().push(place);
        self.extras.len() - 1
    }

    /// Writes the setup of a section. `first`: whether the document begins
    /// with it, after a cover if there is one, or a section of the template
    /// begins; `top`: whether the file does.
    fn sect_pr(&mut self, setup: &PageSetup, rels: &mut Rels, first: bool, top: bool) -> String {
        let theme = &self.doc.theme;
        let mut x = Xml::fragment();
        x.open("w:sectPr", &[]);
        // A page numbering without a footer gets a footer with the number.
        let auto_footer;
        let footer = match (&setup.footer, &setup.numbering) {
            (None, Some(numbering)) => {
                auto_footer = crate::model::Content(vec![Block::Par(Par {
                    text: numbering.line(),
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
        // What the document says comes first, then what the template
        // brings, then what follows from the rest.
        #[derive(Clone, Copy)]
        enum Slot<'c> {
            Own(&'c crate::model::Content),
            Template(usize),
        }
        use crate::template::Pages;
        // New content for a file has no headers but its own.
        let in_file = !self.doc.derived.pieces.is_empty();
        let template = self.doc.template().filter(|_| !in_file);
        let model = template.map(|t| t.section(setup.template_section));
        let brought = |header: bool, pages: Pages| {
            model
                .and_then(|s| s.margins.get(&(header, pages)).copied())
                .map(Slot::Template)
        };
        // The first page of a template is the first page of the document.
        let title_brought = first && model.is_some_and(|s| s.title_page);
        let even_brought = template.is_some_and(|t| t.even_pages);
        // A watermark hangs on the header: a page without one gets an
        // empty one.
        let no_header = crate::model::Content(Vec::new());
        let blank = self.marked.then_some(Slot::Own(&no_header));
        let usual_header = setup
            .header
            .as_ref()
            .map(Slot::Own)
            .or_else(|| brought(true, Pages::Usual))
            .or(blank);
        let footer = setup
            .footer
            .as_ref()
            .map(Slot::Own)
            .or_else(|| brought(false, Pages::Usual))
            .or(footer.map(Slot::Own));
        let even_header = setup
            .even_header
            .as_ref()
            .map(Slot::Own)
            .or_else(|| brought(true, Pages::Even).filter(|_| even_brought))
            .or(usual_header.filter(|_| even));
        let even_footer = setup
            .even_footer
            .as_ref()
            .map(Slot::Own)
            .or_else(|| brought(false, Pages::Even).filter(|_| even_brought))
            .or(footer.filter(|_| even));
        // The same holds for the first page: Word gives it a header and a
        // footer of its own as soon as one of the two is set.
        let title = setup.first_header.is_some() || setup.first_footer.is_some();
        let first_header = setup.first_header.as_ref().map(Slot::Own).or_else(|| {
            if title_brought {
                brought(true, Pages::First).or(blank)
            } else {
                usual_header.filter(|_| title)
            }
        });
        let first_footer = setup.first_footer.as_ref().map(Slot::Own).or_else(|| {
            if title_brought {
                brought(false, Pages::First)
            } else {
                footer.filter(|_| title)
            }
        });
        let kinds = [
            ("default", usual_header, true),
            ("first", first_header, true),
            ("even", even_header, true),
            ("default", footer, false),
            ("first", first_footer, false),
            ("even", even_footer, false),
        ];
        for (at, (kind, content, header)) in kinds.into_iter().enumerate() {
            let shown = match kind {
                "first" => title || title_brought,
                "even" => even,
                _ => true,
            };
            // Word goes on with what the section before had, unless there
            // is something else, be it empty.
            let content = content
                .or_else(|| (shown && self.margins_seen[at]).then_some(Slot::Own(&no_header)));
            self.margins_seen[at] |= content.is_some();
            let index = match content {
                Some(Slot::Own(content)) => self.extra_part(content, header, setup),
                Some(Slot::Template(place)) => match self.template_part(place, setup) {
                    Some(index) => index,
                    None => continue,
                },
                None => continue,
            };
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
        for (name, notes) in [
            ("w:footnotePr", &self.doc.footnotes),
            ("w:endnotePr", &self.doc.endnotes),
        ] {
            if *notes != crate::model::NoteSetup::default() {
                x.open(name, &[]);
                super::note_props(&mut x, notes);
                x.close(name);
            }
        }
        if let Some(start) = setup.start
            && !top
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
        let header = setup.header_distance.or(setup.edge_distance(true));
        let footer = setup.footer_distance.or(setup.edge_distance(false));
        let right = setup.binding == Some(crate::model::Binding::Right);
        // Of pages that mirror each other Word takes the left margin for the
        // inner one.
        let (left, right_margin) = match (right, setup.two_sided) {
            (true, Some(true)) => (m.right, m.left),
            _ => (m.left, m.right),
        };
        x.empty(
            "w:pgMar",
            &[
                ("w:top", &m.top.to_string()),
                ("w:right", &right_margin.to_string()),
                ("w:bottom", &m.bottom.to_string()),
                ("w:left", &left.to_string()),
                ("w:header", &distance(header, m.top)),
                ("w:footer", &distance(footer, m.bottom)),
                (
                    "w:gutter",
                    &setup.gutter.map_or(0, |g| g.0.twips()).to_string(),
                ),
            ],
        );
        // What else the section of the template says, unless the document
        // says something of its own.
        let kept = |name: &str| model.and_then(|s| s.kept.iter().find(|e| e.name == name));
        let keep = |x: &mut Xml, name: &str| {
            if let Some(e) = kept(name) {
                let mut xml = String::new();
                e.write(&mut xml);
                x.raw(&xml);
            }
        };
        if setup.stroke.is_none() {
            keep(&mut x, "w:pgBorders");
        }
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
        if setup.line_numbers.is_none() {
            keep(&mut x, "w:lnNumType");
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
        if setup.numbering.is_some()
            || setup.number_start.is_some() && kept("w:pgNumType").is_none()
        {
            let fmt = setup
                .numbering
                .as_ref()
                .map_or("decimal", |n| n.counter.fmt());
            match setup.number_start {
                Some(start) => x.empty(
                    "w:pgNumType",
                    &[("w:fmt", fmt), ("w:start", &start.to_string())],
                ),
                None => x.empty("w:pgNumType", &[("w:fmt", fmt)]),
            };
        } else if let Some(own) = kept("w:pgNumType") {
            // Only where the section begins do its pages count anew.
            let mut own = own.clone();
            own.attrs.retain(|(key, _)| first || key != "w:start");
            if let Some(start) = setup.number_start {
                own.attrs.retain(|(key, _)| key != "w:start");
                own.attrs.push(("w:start".into(), start.to_string()));
            }
            let mut xml = String::new();
            own.write(&mut xml);
            x.raw(&xml);
        }
        let cols = setup.column_count();
        if cols > 1 {
            let (num, gap) = (cols.to_string(), setup.column_gap().to_string());
            let mut attrs = vec![("w:num", num.as_str())];
            if setup.column_rule == Some(true) {
                attrs.push(("w:sep", "1"));
            }
            let uneven = setup.uneven_columns();
            if uneven.is_empty() {
                attrs.push(("w:space", &gap));
                x.empty("w:cols", &attrs);
            } else {
                attrs.push(("w:equalWidth", "0"));
                x.open("w:cols", &attrs);
                for (width, space) in uneven {
                    x.empty(
                        "w:col",
                        &[("w:w", &width.to_string()), ("w:space", &space.to_string())],
                    );
                }
                x.close("w:cols");
            }
        } else {
            x.empty("w:cols", &[("w:space", "708")]);
        }
        if let Some(v) = setup.valign {
            x.val("w:vAlign", v.valign());
        } else {
            keep(&mut x, "w:vAlign");
        }
        if title || title_brought {
            x.empty("w:titlePg", &[]);
        }
        for name in ["w:textDirection", "w:bidi", "w:rtlGutter", "w:docGrid"] {
            match setup.binding {
                Some(_) if name == "w:rtlGutter" => {
                    if right {
                        x.empty(name, &[]);
                    }
                }
                _ => keep(&mut x, name),
            }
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
        self.bare = false;
    }

    /// Puts the space that is wanted below a table into a paragraph of its
    /// own, in front of something that cannot carry it.
    fn leave_room(&mut self, x: &mut Xml) {
        if let Some(After { space, given: true }) = self.after_table.take()
            && space > 0.0
        {
            gap_par(x, space);
            self.bare = false;
        }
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
        let around = cx;
        let middle;
        let mut outer;
        let cx = if cx.edge == Edge::default() {
            cx
        } else {
            middle = BlockCx {
                edge: Edge::default(),
                ..cx.clone()
            };
            &middle
        };
        for (i, block) in blocks.iter().enumerate() {
            let edge = around.edge.at(i == 0, i + 1 == count);
            let cx = if edge == Edge::default() {
                cx
            } else {
                outer = cx.clone();
                outer.edge = edge;
                &outer
            };
            let sect = if i + 1 == count { sect } else { None };
            if self.tick(x) {
                return;
            }
            // Two tables in a row would grow together in Word: a paragraph
            // one point high keeps them apart.
            // Blocks that write nothing may stand between the two.
            let table = match block {
                Block::Table(_) => true,
                Block::Equation(e, _) => e.in_table(),
                _ => false,
            };
            let table = table || starts_with_table(block);
            let behind_table = x.ends_with("</w:tbl>");
            if table && (self.bare || behind_table) {
                // It carries the space below the first. What the second
                // wants above it counts towards that.
                let own = match block {
                    Block::Table(t) => larger(t.above, edge.above).map(|a| a.0.0.max(0.0)),
                    _ => None,
                };
                let space = match (self.after_table.take().filter(|_| behind_table), own) {
                    (Some(After { space, given: true }), own) => space - own.unwrap_or(0.0),
                    (Some(After { space, .. }), None) => space,
                    _ => 1.0,
                };
                gap_par(x, space);
                self.bare = false;
            }
            match block {
                Block::Par(p) if std::mem::take(&mut self.lead) => {
                    self.marked_par(x, rels, p, cx);
                }
                Block::Par(p) => {
                    self.no_gap = cx.flush_end && i + 1 == count;
                    self.par(x, rels, p, cx, sect);
                }
                Block::Heading(h) => {
                    self.no_gap = cx.flush_end && i + 1 == count;
                    self.heading(x, rels, h, cx, sect);
                }
                Block::List(l) => self.list(x, rels, block, &l.items, cx),
                Block::Enum(e) => self.list(x, rels, block, &e.items, cx),
                Block::Terms(t) => self.terms(x, rels, t, cx),
                Block::Table(t) => {
                    self.flush_breaks(x);
                    if let Some(above) = larger(t.above, edge.above)
                        && above.0.0 > 0.0
                    {
                        // A table has no space of its own in Word: a
                        // paragraph of that height stands in for it.
                        self.space(
                            x,
                            &Space {
                                amount: above,
                                weak: false,
                            },
                        );
                    }
                    // The label of a table is a bookmark in front of it.
                    if let Some(name) = t
                        .label
                        .as_ref()
                        .and_then(|l| self.bookmarks.get(&l.0).cloned())
                    {
                        let id = self.bookmark_start(x, &name);
                        Self::bookmark_end(x, id);
                    }
                    self.table(x, rels, t, cx);
                    let below = larger(t.below, edge.below);
                    self.after_table = Some(After {
                        space: below.map_or(8.0, |b| b.0.0),
                        given: below.is_some(),
                    });
                    self.bare = false;
                    continue;
                }
                // These have become sections.
                Block::Turn(_) => {}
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
                    self.leave_room(x);
                    self.bare = false;
                    self.toc(x, t, cx);
                }
                Block::Bibliography(b) => {
                    self.flush_breaks(x);
                    self.bibliography(x, rels, b, cx);
                }
                Block::Index(i) => {
                    self.flush_breaks(x);
                    self.leave_room(x);
                    self.bare = false;
                    self.index(x, i, cx.avail);
                }
                Block::Quote(q) => self.quote(x, rels, q, cx),
                Block::Code(c) => self.code(x, c, cx),
                Block::Divider(d) => self.divider(x, d, cx),
                Block::Space(s) => self.space(x, s),
                Block::Figure(g) => {
                    self.figure(x, rels, g, cx);
                    // A figure may end in a table.
                    continue;
                }
                Block::Change(c) => {
                    // What the change holds may be gone one day. Then what
                    // was in front of it is in front of what follows.
                    let bare = self.bare || x.ends_with("</w:tbl>");
                    self.block_change(x, rels, c, cx);
                    self.bare = bare;
                    continue;
                }
                Block::Control(c) => {
                    self.block_control(x, rels, c, cx);
                    // A control may end in a table.
                    continue;
                }
                Block::Equation(e, formula) => {
                    if self.equation(x, e, formula, cx) {
                        self.bare = false;
                        continue;
                    }
                }
            }
            // A list or a quotation may end in a table.
            let breaks = matches!(block, Block::Pagebreak | Block::Colbreak);
            if breaks || !x.ends_with("</w:tbl>") {
                self.after_table = None;
            }
        }
    }

    /// Counts a step of the work and tells whether to stop: the time is
    /// up, or the parts have outgrown the limit. `x` is the part being
    /// written.
    fn tick(&mut self, x: &Xml) -> bool {
        self.written += 1;
        // Looked at every 64 steps, and sooner if one step wrote a lot.
        let len = x.len();
        let other_part = len.saturating_add(1 << 20) < self.next_len;
        if self.written >= self.next_check || len >= self.next_len || other_part {
            self.next_check = self.written + 64;
            self.next_len = x.len().saturating_add(1 << 20);
            if let Some(deadline) = self.deadline {
                self.timed_out |= std::time::Instant::now() >= deadline;
            }
            self.too_large |= self.stored_bytes.saturating_add(x.len()) > self.max_bytes;
        }
        self.timed_out || self.too_large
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
        // What the paragraph and its style keep free at the sides is not
        // there for a picture.
        let twips = |l: Option<Length>| l.map_or(0, |l| l.twips().max(0));
        let mut kept = twips(par.indent) + twips(par.indent_end);
        if style == Some("Quote") {
            let own = self.doc.styles.get("quote").map(|s| &s.par);
            let side = |given: Option<Length>, set: Option<Length>| {
                if given.is_some() {
                    0
                } else {
                    twips(set.or(Some(Length::mm(10.0))))
                }
            };
            kept += side(par.indent, own.and_then(|p| p.indent));
            kept += side(par.indent_end, own.and_then(|p| p.indent_end));
        }
        self.avail = (cx.avail - kept).max(20);
        // What the place of the paragraph adds to its own properties.
        let after_table = self.after_table.take();
        self.bare = false;
        // The space its style keeps above it, where that counts.
        let styled = style.filter(|_| after_table.is_some_and(|a| a.given));
        let styled = styled.map_or(0.0, |style| {
            let template = self.doc.template().and_then(|t| t.styles.as_ref());
            self.styles.space_above(style, template)
        });
        let no_gap = std::mem::take(&mut self.no_gap);
        let page_break = std::mem::take(&mut self.page_break);
        let fit = |par: &ParProps, style: Option<&str>| {
            let mut par = par.clone();
            if cx.edge != Edge::default() {
                par.above = larger(par.above, cx.edge.above);
                par.below = larger(par.below, cx.edge.below);
            }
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
            if (cx.sticky || cx.edge.keep) && par.sticky.is_none() {
                par.sticky = Some(true);
            }
            if par.tabs.is_none() {
                par.tabs = cx.tabs.clone();
            }
            // Word puts no space under a table. Text that follows one keeps
            // a little distance, unless it is a caption or brings its own.
            // Where both ask for a space, the larger one counts.
            if let Some(After { space, given }) = after_table {
                let own_space = style.is_some_and(|s| s == "Caption" || s.starts_with("Heading"));
                let there = match par.above {
                    Some(own) => Some(own.0.0),
                    None => own_space.then_some(styled),
                };
                if there.is_none_or(|own| given && own < space) {
                    par.above = Some(Size(Length::pt(space)));
                }
            }
            if no_gap {
                par.below.get_or_insert(Size(Length::ZERO));
            }
            // A list with a space of its own between its entries.
            if let Some(gap) = cx.gap {
                par.tight.get_or_insert(false);
                par.below.get_or_insert(gap);
                par.above.get_or_insert(Size(Length::ZERO));
            }
            if page_break {
                par.page_break_before = Some(true);
            }
            par
        };
        let uncounted =
            self.lines_in_part && !self.section.numbered || par.line_numbers == Some(false);
        let was = self.was.take().map(|(was, old_style)| {
            let id = self.id();
            let author = self.signer(was.author.as_deref());
            let style = match &was.style {
                Some(s) => Some(self.styles.id(&s.0).to_owned()),
                None => old_style,
            };
            let extra = ParExtra {
                style: style.as_deref(),
                num,
                uncounted,
                ..ParExtra::default()
            };
            let before = fit(&was.par, style.as_deref());
            let mut x = Xml::fragment();
            let attrs = crate::track::signature(id, &author, was.date.as_deref());
            let attrs: Vec<(&str, &str)> = attrs.iter().map(|(k, v)| (&**k, &**v)).collect();
            x.open("w:pPrChange", &attrs).open("w:pPr", &[]);
            super::props::par_props(&mut x, &before, text.dir, &extra, theme);
            x.close("w:pPr").close("w:pPrChange");
            x.finish()
        });
        let par = fit(par, style);
        let mut mark = Xml::fragment();
        rpr(&mut mark, text, RunExtra::default(), theme);
        let mark = mark.finish();
        let extra = ParExtra {
            was: was.as_deref(),
            style,
            num,
            uncounted,
            sect,
            mark: (!mark.is_empty()).then_some(mark.as_str()),
            drop_cap: self.frame,
            ..ParExtra::default()
        };
        x.open("w:p", &[]);
        ppr(x, &par, text.dir, &extra, theme);
        if let Some(kind) = self.note_mark.take() {
            note_mark(x, kind);
        }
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
        // A large first letter is a paragraph of its own before the text.
        let cap = match &p.drop_cap {
            Some(crate::model::DropCap(Some(cap))) => crate::model::first_letter(&p.text)
                .map(|(letter, rest, span)| (cap, letter, rest, span)),
            _ => None,
        };
        let below;
        let mut par = &p.par;
        if let Some((cap, letter, _, span)) = cap {
            self.drop_cap(x, cap, (letter, span), style.as_deref(), &text, &p.par, cx);
            // The space above went to the letter.
            below = ParProps {
                above: Some(Size(Length::ZERO)),
                page_break_before: Some(false),
                ..p.par.clone()
            };
            par = &below;
        }
        self.was = p.was.clone().map(|w| (w, cx.style.clone()));
        let stops;
        if let Some(tabs) = self.line_end(p, style.as_deref(), &text, cx) {
            stops = ParProps {
                tabs: Some(tabs),
                ..par.clone()
            };
            par = &stops;
            self.tabbed = true;
        }
        // The first paragraph of a list item carries the number.
        self.open_par(x, style.as_deref(), &text, par, cx, None, sect);
        let mark = p
            .label
            .as_ref()
            .and_then(|l| self.bookmarks.get(&l.0).cloned());
        let id = mark.map(|name| self.bookmark_start(x, &name));
        if let Some((_, _, rest, span)) = cap {
            let rest = vec![Inl::Text(rest.to_owned())];
            let first = match span {
                None => rest,
                Some(s) => vec![Inl::Span(crate::model::Span {
                    text: Inline(rest),
                    ..s.clone()
                })],
            };
            self.inline(x, rels, &first, &text, None);
            self.inline(x, rels, &p.text.0[1..], &text, None);
        } else {
            self.inline(x, rels, &p.text.0, &text, None);
        }
        self.tabbed = false;
        keep_in_line(x, &p.text.0);
        if let Some(id) = id {
            Self::bookmark_end(x, id);
        }
        x.close("w:p");
    }

    /// The tab stop at the end of the line for a paragraph whose text goes
    /// there with "repeat", if an ordinary one does the same as the tab that
    /// Word aligns to the margin: other programs do not know the latter.
    fn line_end(
        &self,
        p: &Par,
        style: Option<&str>,
        text: &TextProps,
        cx: &BlockCx,
    ) -> Option<Vec<crate::model::TabStop>> {
        use crate::model::{TabAlign, TabStop};
        use crate::values::Dir;
        let doc = self.doc;
        let margin = matches!(style, Some("Header" | "Footer"));
        let key = match style {
            None => "normal",
            Some("Header") => "header",
            Some("Footer") => "footer",
            Some(_) => return None,
        };
        let plain = |p: &ParProps| {
            p.tabs.is_none()
                && p.indent.is_none()
                && p.indent_end.is_none()
                && p.first_line_indent.is_none()
                && p.hanging_indent.is_none()
                && matches!(p.alignment(), None | Some(HAlign::Left | HAlign::Start))
        };
        // The style of the paragraph, and in a cell that of the table with
        // those it goes back to.
        let mut styled = ["normal", "paragraph", key].iter().all(|name| {
            doc.styles
                .get(*name)
                .is_none_or(|s| plain(&s.par) && s.props.dir.is_none() && s.extends.is_none())
        });
        let mut at = cx.cell.as_deref();
        for _ in 0..=doc.styles.len() {
            let Some(name) = at else { break };
            let Some(s) = doc.styles.get(name) else {
                styled &= name == "table";
                break;
            };
            styled &= plain(&s.par) && s.props.dir.is_none();
            styled &= s
                .table
                .as_ref()
                .is_none_or(crate::model::TableLook::sets_text_at_the_start);
            let base = (name != "table").then_some("table");
            at = s.extends.as_deref().or(base);
        }
        let wide =
            cx.cell.is_some() || cx.avail == self.section.text && cx.avail == self.section.column;
        if doc.template().is_some()
            || !doc.derived.pieces.is_empty()
            || p.was.is_some()
            || p.drop_cap.is_some()
            || cx.indent != 0
            || cx.list.is_some()
            || !matches!(cx.align, None | Some(HAlign::Left | HAlign::Start))
            || (cx.tabs.is_some() && !margin)
            || !matches!(text.dir.or(doc.props.dir), None | Some(Dir::Ltr))
            || !(wide && styled && plain(&p.par) && plain(&doc.par))
        {
            return None;
        }
        let stop = |at: i32, align, leader| TabStop {
            at: Size(Length::pt(f64::from(at) / 20.0)),
            align,
            leader,
        };
        let mut tabs = Vec::new();
        if let Some(leader) = only_leader(&p.text.0) {
            tabs.push(stop(cx.avail, TabAlign::Right, leader));
        } else {
            // Several places share the room that the words leave.
            let size = text.size.or(doc.props.size).map_or(11.0, |s| s.0.0);
            let avail = f64::from(cx.avail) / 20.0;
            let (before, places) = several_leaders(&p.text.0, size, avail)?;
            let words = before + places.iter().map(|(_, w)| w).sum::<f64>();
            let each = (avail - words) / places.len() as f64;
            if each < 9.0 {
                return None;
            }
            let mut at = before;
            for (n, (leader, after)) in places.iter().enumerate() {
                at += each;
                tabs.push(if n + 1 == places.len() {
                    stop(cx.avail, TabAlign::Right, *leader)
                } else {
                    stop((at * 20.0).round() as i32, TabAlign::Left, *leader)
                });
                at += after;
            }
        }
        if margin {
            // The stops the style has for pages of the document.
            let width = doc.page.text_width();
            for at in [width / 2, width] {
                if at != cx.avail {
                    tabs.push(stop(at, TabAlign::Clear, Leader::None));
                }
            }
        }
        Some(tabs)
    }

    /// Writes the large first letter of a paragraph: as high as its lines,
    /// so that it stands on the last of them.
    #[allow(clippy::too_many_arguments)]
    fn drop_cap(
        &mut self,
        x: &mut Xml,
        cap: &crate::model::DropCapSpec,
        (letter, span): (&str, Option<&crate::model::Span>),
        style: Option<&str>,
        text: &TextProps,
        par: &ParProps,
        cx: &BlockCx,
    ) {
        use crate::values::LineSpacing;
        let doc = self.doc;
        let template = doc.template().and_then(|t| t.styles.as_ref());
        let (size, lines, font) = self.styles.letters(style.unwrap_or("Normal"), template);
        let size = text.size.map(|s| s.0.0).or(size).unwrap_or(11.0);
        let font = text
            .font
            .as_ref()
            .map(|f| f.0.clone())
            .or(font)
            .or_else(|| doc.theme.body_font.as_ref().map(|f| f.0.clone()))
            .unwrap_or_else(|| "Calibri".to_owned());
        let of_text = Letters::of(&font);
        let of_cap = cap.font.as_ref().map_or(of_text, |f| Letters::of(&f.0));
        let natural = (of_text.up + of_text.down) * size;
        // The distance from line to line, and what of it lies above the
        // letters of the first line.
        let (pitch, extra) = match par.line_spacing.or(lines) {
            // Word adds what is more than the letters need below them.
            Some(LineSpacing::Multiple(m)) => (natural * m, 0.0),
            Some(LineSpacing::Exact(l)) => (l.0, l.0 * 0.8 - of_text.up * size),
            Some(LineSpacing::AtLeast(l)) => (natural.max(l.0), (l.0 - natural).max(0.0)),
            None => (natural, 0.0),
        };
        // It takes no more of the page than there is, and no more than Word
        // takes for a line.
        let most = (f64::from(self.section.height) / 20.0).min(1584.0);
        let n = f64::from(cap.lines.0)
            .min((most / pitch.max(0.1)).floor())
            .max(1.0);
        let tall = (n - 1.0) * pitch + of_text.cap * size;
        // Word cuts off what rises above the first line, such as the dots
        // of an umlaut: such a letter is set smaller, dots and all.
        let marked = letter.chars().any(|c| {
            matches!(c, 'À'..='Å' | 'È'..='Ï' | 'Ñ'..='Ö' | 'Ù'..='Ý' | '\u{300}'..='\u{36F}')
                || (c.is_uppercase() && matches!(c, '\u{100}'..='\u{17F}'))
                || crate::model::belongs(c)
        });
        let rises = if marked { 1.3 } else { 1.0 };
        let letter_size = (tall / (of_cap.cap * rises)).clamp(1.0, 1638.0);
        // A little less than the lines, or Word lets one more line run
        // around the letter. In a line of fixed height Word sets the text
        // at four fifths of it.
        // Word takes lines up to 22 inches.
        let height = (n * pitch - 1.0).clamp(1.0, 1584.0);
        let down =
            (extra + of_text.up * size + (n - 1.0) * pitch - 0.8 * height).clamp(-1584.0, 1584.0);
        let mut props = text.merged(&span.map_or_else(TextProps::default, |s| {
            Self::span_props(&s.kind).0.merged(&s.props)
        }));
        props.size = Some(Size(Length::pt((letter_size * 2.0).round() / 2.0)));
        props.baseline_shift = Some(Length::pt(-down));
        props.font = cap.font.clone().or(props.font);
        props.color = cap.color.map(Into::into).or(props.color);
        props.bold = cap.bold.or(props.bold);
        let frame = ParProps {
            above: par.above,
            below: Some(Size(Length::ZERO)),
            line_spacing: Some(LineSpacing::Exact(Length::pt(height))),
            sticky: Some(true),
            page_break_before: par.page_break_before,
            stroke: par.stroke.clone(),
            inset: par.inset,
            indent: par.indent,
            first_line_indent: Some(Size(Length::ZERO)),
            fill: par.fill,
            ..ParProps::default()
        };
        let gap = cap.gap.map_or(0, |g| g.0.twips());
        self.frame = Some((n as u32, cap.margin, gap));
        self.open_par(x, style, &props, &frame, cx, None, None);
        self.frame = None;
        let span_style = span
            .and_then(|s| s.style.as_ref())
            .map(|s| self.styles.id(&s.0).to_owned());
        self.inline(
            x,
            &mut Rels::default(),
            &[Inl::Text(letter.to_owned())],
            &props,
            span_style.as_deref(),
        );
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
        let num = (!h.numbered
            && h.outlined
            && h.style.is_none()
            && (self.heading_pattern.is_some() || self.numbered_styles.contains(&style)))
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
        self.was = h
            .was
            .clone()
            .map(|w| (w, Some(format!("Heading{}", h.level))));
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
        let cx = &BlockCx {
            edge: cx.edge.with(q.above, q.below),
            ..cx.clone()
        };
        let mut cx = cx.clone();
        if cx.text.size.is_none() {
            // In a note it has the size of that.
            cx.text.size = cx.note_size;
        }
        let cx = &cx;
        let signed = q.attribution.is_some();
        let inner = BlockCx {
            style: Some("Quote".into()),
            edge: cx.edge.at(true, !signed),
            ..cx.clone()
        };
        let cx = &BlockCx {
            edge: cx.edge.at(false, signed),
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
            let plain = TextProps {
                italic: Some(false),
                ..text
            };
            // The attribution is written from where it stands: headings
            // and figures in its notes are known by their place.
            // The dash has the looks from around as well.
            let dash = crate::adapt::dress(who).map_or_else(|| plain.clone(), |d| plain.merged(d));
            run_text(x, "\u{2014} ", &dash, RunExtra::default(), &self.doc.theme);
            self.inline(x, rels, &who.0, &plain, None);
            x.close("w:p");
        }
    }

    /// Writes a list of terms: paragraphs whose first line hangs out, in
    /// the style of list entries.
    fn terms(&mut self, x: &mut Xml, rels: &mut Rels, t: &crate::arrange::Terms, cx: &BlockCx) {
        let gap = t.spacing.or(cx.gap);
        let mut text = cx.text.merged(&t.props);
        if text.size.is_none() {
            text.size = cx.note_size;
        }
        let further = (t.indent.twips() + t.hanging.twips()).max(0);
        let count = t.items.len();
        let edge = cx.edge.with(t.above, t.below);
        for (i, item) in t.items.iter().enumerate() {
            let inner = BlockCx {
                style: Some(self.styles.id("list").to_owned()),
                text: text.clone(),
                align: cx.align,
                indent: cx.indent + further,
                avail: (cx.avail - further).max(720),
                list: None,
                tight: t.tight && gap.is_none(),
                gap,
                note_size: None,
                sticky: cx.sticky,
                markers: Vec::new(),
                tabs: None,
                flush_end: cx.flush_end && i + 1 == count,
                cell: None,
                edge: edge.at(i == 0, i + 1 == count),
            };
            self.blocks(x, rels, &item.0, &inner, None);
        }
    }

    fn code(&mut self, x: &mut Xml, c: &Code, cx: &BlockCx) {
        let text = cx.text.merged(&c.props);
        let lines = c.lines();
        let theme = &self.doc.theme;
        let pieces = |x: &mut Xml, line: &crate::highlight::Line| {
            for (piece, class) in line {
                match class.color() {
                    Some(color) => {
                        let own = TextProps {
                            color: Some(color.into()),
                            ..text.clone()
                        };
                        run_text(x, piece, &own, RunExtra::default(), theme);
                    }
                    None => run_text(x, piece, &text, RunExtra::default(), theme),
                }
            }
        };
        if !c.line_numbers && c.marked_lines.is_empty() {
            self.open_par(x, Some("Code"), &text, &c.par, cx, None, None);
            for (i, line) in lines.iter().enumerate() {
                if i > 0 {
                    x.open("w:r", &[]).empty("w:br", &[]).close("w:r");
                }
                pieces(x, line);
            }
            x.close("w:p");
            return;
        }
        // Each line is a paragraph, so that it can have a number and a
        // background. Between them is no space.
        let last = lines.len() - 1;
        let number = c.line_numbers.then(|| {
            let size = text.size.map_or(9.5, |s| s.0.0);
            let digits = (c.first_line as usize + last).to_string().len().max(2);
            // The digits of a font for code are 0.6 of its size wide.
            let wide = (digits as f64 * size * 0.6 * 20.0).ceil() as i32;
            let indent = c.par.indent.map_or(0, |l| l.twips());
            let mut def = Abstract {
                within: self.open_lists,
                ..Abstract::default()
            };
            let digits = Pattern::parse("1").unwrap_or_default();
            def.levels[0] = Some(Level {
                marker: Marker::Number(digits, false, c.first_line),
                at: cx.indent + indent + wide,
                body: 160,
                style: None,
                space_after: false,
                to_the_left: true,
                look: TextProps {
                    color: Some(Color::hex(0x80_80_80).into()),
                    ..TextProps::default()
                },
                raw: None,
            });
            (self.numbering.add(def), 0)
        });
        let none = Some(Size(Length::ZERO));
        let mark = c.marked_fill.unwrap_or(Color::hex(0xFF_F3_BF));
        let no_gap = std::mem::take(&mut self.no_gap);
        for (i, line) in lines.iter().enumerate() {
            self.no_gap = no_gap && i == last;
            let mut par = c.par.clone();
            if i > 0 {
                par.above = none;
                par.page_break_before = None;
            }
            if i < last {
                par.below = none;
            }
            if c.marked_lines.contains(&(c.first_line + i as u32)) {
                par.fill = Some(mark);
            }
            let cx = if number.is_some() {
                par.indent = None;
                &BlockCx {
                    indent: 0,
                    ..cx.clone()
                }
            } else {
                cx
            };
            self.open_par(x, Some("Code"), &text, &par, cx, number, None);
            pieces(x, line);
            x.close("w:p");
        }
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
                    to_the_left: false,
                    look: TextProps::default(),
                    raw: None,
                })
            }
            Block::Enum(e) => {
                let pattern = Pattern::parse(e.numbering.as_deref().unwrap_or("1.")).ok()?;
                // Numbers with the levels above them need more room.
                let room = if e.full {
                    360 + 180 * depth as i32
                } else {
                    360
                };
                Some(Level {
                    marker: Marker::Number(pattern, e.full, e.start.unwrap_or(1)),
                    at: base + e.indent.map_or(360, |s| s.0.twips()),
                    body: e.body_indent.map_or(room, |s| s.0.twips()).max(60),
                    style: None,
                    space_after: false,
                    to_the_left: false,
                    look: TextProps::default(),
                    raw: None,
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
        let (tight, gap, props, edge) = match block {
            Block::List(l) => (l.tight, l.spacing, &l.props, (l.above, l.below)),
            Block::Enum(e) => (e.tight, e.spacing, &e.props, (e.above, e.below)),
            _ => return,
        };
        let edge = cx.edge.with(edge.0, edge.1);
        let gap = gap.or(cx.gap);
        // A space of its own between the entries wins over "tight".
        let tight = tight && gap.is_none();
        let mut list_text = cx.text.merged(props);
        if list_text.size.is_none() {
            list_text.size = cx.note_size;
        }
        // A list inside an item of another list is its next level. It
        // shares the numbering definition if its level is still free or
        // has the same shape; otherwise it gets a definition of its own.
        let (own, start, silent) = match block {
            Block::List(l) => (
                &l.style,
                None,
                l.marker.0.is_empty() && l.indent.is_none() && l.body_indent.is_none(),
            ),
            Block::Enum(e) => (
                &e.style,
                e.start,
                e.numbering.is_none() && !e.full && e.indent.is_none() && e.body_indent.is_none(),
            ),
            _ => return,
        };
        // A list that says nothing about its marks is the next level of
        // the list style around it.
        let around = cx.list.and_then(|(parent, level)| {
            let style = self.numbering.style(parent);
            let depth = usize::from(level) + 1;
            let same = match own {
                Some(s) => {
                    let wanted = self.list_styles.get(&s.0);
                    wanted.and_then(|d| d.style.as_deref()) == style
                }
                None => silent && style.is_some(),
            };
            (same && depth < crate::model::MAX_LIST_LEVELS).then_some((parent, depth))
        });
        let again = cx.list.is_some_and(|at| !self.sublists.insert(at));
        let (num_id, depth) = match cx.list {
            _ if around.is_some() => {
                let (parent, depth) = around.unwrap_or_default();
                // The lists around it count on.
                let level = self.numbering.level(parent, depth).cloned();
                match level {
                    Some(mut level) if start.is_some() || again => {
                        if let (Marker::Number(_, _, first), Some(n)) = (&mut level.marker, start) {
                            *first = n;
                        }
                        (self.numbering.anew(parent, depth, &level), depth)
                    }
                    _ => (parent, depth),
                }
            }
            _ if let Some(def) = own.as_ref().and_then(|s| self.list_styles.get(&s.0)) => {
                let mut def = def.clone();
                def.starts[0] = start;
                def.within = self.open_lists;
                (self.numbering.add(def), 0)
            }
            Some((parent, level)) if usize::from(level) + 1 < crate::model::MAX_LIST_LEVELS => {
                let depth = usize::from(level) + 1;
                let base = self
                    .numbering
                    .level(parent, depth - 1)
                    .map_or(cx.indent, |l| l.text_at() - 360);
                let Some(wanted) = Self::level_for(block, depth, base, &cx.markers) else {
                    return;
                };
                let first = |l: &Level| match l.marker {
                    Marker::Number(_, _, n) => Some(n),
                    Marker::Bullet(_) => None,
                };
                let begins = |l: &Level| match l.marker {
                    Marker::Number(_, _, n) => {
                        Some(self.numbering.start(parent, depth).unwrap_or(n))
                    }
                    Marker::Bullet(_) => None,
                };
                match self.numbering.level(parent, depth) {
                    None => {
                        self.numbering.set_level(parent, depth, wanted);
                        (parent, depth)
                    }
                    Some(l)
                        if l.like(&wanted)
                            && begins(l) == first(&wanted)
                            && (!again || first(l).is_none()) =>
                    {
                        (parent, depth)
                    }
                    // The numbers of the levels above go on.
                    Some(_) => (self.numbering.anew(parent, depth, &wanted), depth),
                }
            }
            // Deeper than Word's nine levels, or not in a list: a new list.
            _ => {
                let base = cx.indent - if cx.list.is_some() { 360 } else { 0 };
                let Some(level) = Self::level_for(block, 0, base.max(0), &cx.markers) else {
                    return;
                };
                let mut def = Abstract {
                    within: self.open_lists,
                    ..Abstract::default()
                };
                def.levels[0] = Some(level);
                (self.numbering.add(def), 0)
            }
        };
        let text_at = self
            .numbering
            .level(num_id, depth)
            .map_or(720, Level::text_at);
        // A template can tie a paragraph style to each level of a list style.
        let level = self.numbering.level(num_id, depth);
        let tied = level
            .filter(|l| l.raw.is_some())
            .and_then(|l| l.style.clone());
        let style = tied.unwrap_or_else(|| self.styles.id("list").to_owned());
        let markers = match block {
            Block::List(l) if !l.marker.0.is_empty() => l.marker.0.clone(),
            _ => cx.markers.clone(),
        };
        let count = items.len();
        self.open_lists += 1;
        let numbers = match block {
            Block::Enum(e) => Some(&e.items.numbers),
            _ => None,
        };
        let mut num_id = num_id;
        for (i, item) in items.iter().enumerate() {
            let number = numbers.and_then(|n| n.get(&i));
            if let Some(n) = number
                && let Some(mut level) = self.numbering.level(num_id, depth).cloned()
            {
                if let Marker::Number(_, _, first) = &mut level.marker {
                    *first = *n;
                }
                num_id = self.numbering.anew(num_id, depth, &level);
            }
            let last = cx.flush_end && i + 1 == count;
            self.sublists.remove(&(num_id, depth as u8));
            let mut blocks = item.0.as_slice();
            let sole = blocks.len() <= 1;
            let edge = edge.at(i == 0, i + 1 == count);
            let mut inner = BlockCx {
                edge: edge.at(true, sole),
                style: Some(style.clone()),
                text: list_text.clone(),
                align: cx.align,
                indent: text_at,
                avail: (cx.avail - (text_at - cx.indent)).max(720),
                list: Some((num_id, depth as u8)),
                tight,
                gap,
                note_size: None,
                sticky: cx.sticky,
                markers: markers.clone(),
                tabs: None,
                flush_end: last,
                cell: None,
            };
            self.no_gap = last && sole;
            // The first paragraph carries the marker. An item that starts
            // with something else gets an empty paragraph for it.
            match blocks.first() {
                Some(Block::Par(p)) => {
                    self.marked_par(x, rels, p, &inner);
                    blocks = &blocks[1..];
                    inner.edge = edge.at(false, true);
                }
                // The paragraph stands in a control.
                Some(block) if leads(block) => {
                    self.lead = true;
                    inner.edge = edge;
                }
                _ => {
                    let text = inner.text.clone();
                    inner.edge = edge.at(true, blocks.is_empty());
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
                    inner.edge = edge.at(false, true);
                }
            }
            self.blocks(x, rels, blocks, &inner, None);
        }
        self.open_lists -= 1;
    }

    /// Writes the paragraph of an entry of a list that carries the mark.
    fn marked_par(&mut self, x: &mut Xml, rels: &mut Rels, p: &crate::model::Par, cx: &BlockCx) {
        let style_id = match &p.style {
            Some(s) => self.styles.id(&s.0).to_owned(),
            None => cx
                .style
                .clone()
                .unwrap_or_else(|| self.styles.id("list").to_owned()),
        };
        let text = cx.text.merged(&p.props);
        // A floating picture alone in an entry: the line that
        // carries the bullet keeps its height.
        let usual;
        let par = if is_anchor(p) {
            usual = ParProps {
                line_spacing: None,
                above: None,
                below: None,
                ..p.par.clone()
            };
            &usual
        } else {
            &p.par
        };
        self.was = p.was.clone().map(|w| (w, cx.style.clone()));
        self.open_par(x, Some(&style_id), &text, par, cx, cx.list, None);
        let mark = p
            .label
            .as_ref()
            .and_then(|l| self.bookmarks.get(&l.0).cloned());
        let id = mark.map(|name| self.bookmark_start(x, &name));
        self.inline(x, rels, &p.text.0, &text, None);
        keep_in_line(x, &p.text.0);
        if let Some(id) = id {
            Self::bookmark_end(x, id);
        }
        x.close("w:p");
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
            "underline" => p.underline = Some(Underline::plain(true)),
            "strike" => p.strike = Some(Strike(true)),
            "highlight" => p.highlight = Some(Highlight::Marker("yellow")),
            "sub" => p.script = Some(Script::Sub),
            "super" => p.script = Some(Script::Super),
            "smallcaps" => p.smallcaps = Some(true),
            "upper" => p.case = Some(Case::Upper),
            "lower" => p.case = Some(Case::Lower),
            "overline" => p.finer.overline = Some(crate::finer::Overline(true)),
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
        for (at, item) in items.iter().enumerate() {
            let next = items.get(at + 1);
            if self.tick(x) {
                return;
            }
            match item {
                // The mark of a note stands right at the word.
                Inl::Text(t) if next.is_some_and(|n| self.is_note(n)) => {
                    run_text(x, t.trim_end_matches([' ', '\u{a0}']), base, extra, theme);
                }
                Inl::Text(t) => run_text(x, t, base, extra, theme),
                Inl::Span(span) => {
                    let (preset, preset_style) = Self::span_props(&span.kind);
                    let props = base.merged(&preset).merged(&span.props);
                    let own = span.style.as_ref().map(|s| self.styles.id(&s.0).to_owned());
                    let new = own.as_deref().or(preset_style).or(style);
                    match &span.was {
                        Some(was) => {
                            self.span_was(x, rels, span, was, (base, style), (&props, new));
                        }
                        None => self.inline(x, rels, &span.text.0, &props, new),
                    }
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
                Inl::Repeat(leader, props) => {
                    x.open("w:r", &[]);
                    rpr(x, &base.merged(props), extra, theme);
                    if self.tabbed {
                        x.empty("w:tab", &[]).close("w:r");
                        continue;
                    }
                    let leader = match leader {
                        Leader::None => "none",
                        Leader::Dots => "dot",
                        Leader::Dashes => "hyphen",
                        Leader::Line => "underscore",
                        Leader::MiddleDots => "middleDot",
                    };
                    x.empty(
                        "w:ptab",
                        &[
                            ("w:relativeTo", "margin"),
                            ("w:alignment", "right"),
                            ("w:leader", leader),
                        ],
                    );
                    x.close("w:r");
                }
                Inl::PageNumber(n) => page_number(x, "PAGE", n.as_deref(), base, extra, theme),
                Inl::PageCount(n) => {
                    page_number(x, "NUMPAGES", n.as_deref(), base, extra, theme);
                }
                Inl::Counter(c) => self.counter(x, c, base, extra),
                Inl::Mark(m) => self.remembered(x, m),
                Inl::Running(r) => self.running(x, r, base, extra),
                Inl::Field(f) => {
                    let props = base.merged(&f.props);
                    let (code, shown, dirty) = field_code(f, self.doc);
                    field(x, &code, &shown, dirty, &props, extra, theme);
                }
                Inl::Cite(c) => self.cite(x, rels, c, base, style, next),
                Inl::IndexEntry(e) => self.index_entry(x, e, base, extra),
                Inl::RunningHeading(h) => {
                    // Built-in heading styles can be named by their level,
                    // in any language of Word. Until Word works the fields
                    // out they show the first heading of the level, as a
                    // document saved by Word does.
                    let props = base.merged(&h.props);
                    let level = h.level.clamp(1, 9);
                    let last = match h.pick {
                        crate::tally::RunningPick::Last => " \\l",
                        _ => "",
                    };
                    let first = self.toc.iter().find(|e| e.level == level);
                    if h.numbered
                        && (self.heading_pattern.is_some()
                            || self.numbered_styles.contains(&format!("Heading{level}")))
                    {
                        let number = first.and_then(|e| e.number.clone()).unwrap_or_default();
                        let code = format!("STYLEREF {level}{last} \\n");
                        field(x, &code, &number, false, &props, extra, theme);
                        run_text(x, " ", &props, extra, theme);
                    }
                    let title = first.map(|e| e.title.clone()).unwrap_or_default();
                    let code = format!("STYLEREF {level}{last}");
                    field(x, &code, &title, false, &props, extra, theme);
                }
                Inl::Ref(r) => self.reference(x, r, base, extra),
                Inl::Image(p) => self.picture(x, rels, p),
                Inl::Chart(c) => self.chart(x, rels, c),
                Inl::Diagram(d) => self.diagram(x, rels, d),
                Inl::Shape(s) => {
                    let letters = base.size.map(|s| s.0.0).or_else(|| {
                        let template = self.doc.template().and_then(|t| t.styles.as_ref());
                        self.styles.letters(style.unwrap_or("Normal"), template).0
                    });
                    self.shape(x, rels, s, letters.unwrap_or(11.0));
                }
                Inl::Group(g) => self.group(x, rels, g),
                Inl::Math(m, formula) => {
                    let props = formula_props(base, m.size, m.color);
                    let said = self.said_start(x, m.alt.as_deref());
                    Formulas::new(x, &props, m.font.as_ref(), false, theme).write(&formula.body);
                    Self::said_end(x, said);
                }
                Inl::Footnote(n) => self.note(x, n, "footnote", base),
                Inl::Endnote(n) => self.note(x, n, "endnote", base),
                Inl::Comment(c) => self.comment(x, rels, c, base, style),
                Inl::Change(c) => {
                    let mut inner = Xml::fragment();
                    self.inline(&mut inner, rels, &c.text.0, base, style);
                    let mut runs = inner.finish();
                    if c.deleted {
                        // Text that was taken out has an element of its
                        // own. The text itself is escaped, so these marks
                        // are the writer's.
                        runs = runs
                            .replace(
                                "<w:t xml:space=\"preserve\">",
                                "<w:delText xml:space=\"preserve\">",
                            )
                            .replace("</w:t>", "</w:delText>")
                            .replace(
                                "<w:instrText xml:space=\"preserve\">",
                                "<w:delInstrText xml:space=\"preserve\">",
                            )
                            .replace("</w:instrText>", "</w:delInstrText>");
                    }
                    let id = self.id().to_string();
                    let author = self.signer(c.author.as_deref());
                    let mut attrs = vec![("w:id", id.as_str()), ("w:author", author.as_str())];
                    if let Some(date) = &c.date {
                        attrs.push(("w:date", date));
                    }
                    let name = if c.deleted { "w:del" } else { "w:ins" };
                    x.open(name, &attrs).raw(&runs).close(name);
                }
                Inl::Control(c) => self.control(x, c, base, extra),
            }
        }
    }

    /// The name a comment or a change is signed with.
    fn signer(&self, given: Option<&str>) -> String {
        given
            .or(self.doc.info.author.0.first().map(String::as_str))
            .unwrap_or("Author")
            .to_owned()
    }

    /// Writes the text a comment is about, with the marks around it, and
    /// stores the comment and its answers.
    fn comment(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        c: &crate::model::Comment,
        base: &TextProps,
        style: Option<&str>,
    ) {
        let first = self.comments.len();
        let said = std::iter::once((&c.comment, &c.author, &c.initials, &c.date)).chain(
            c.replies
                .iter()
                .map(|r| (&r.comment, &r.author, &r.initials, &r.date)),
        );
        for (i, (text, author, initials, date)) in said.enumerate() {
            let author = self.signer(author.as_deref());
            let initials = initials.clone().unwrap_or_else(|| {
                author
                    .split_whitespace()
                    .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
                    .take(3)
                    .collect()
            });
            let mut runs = Xml::fragment();
            // A comment holds text only, so it needs no relationships.
            let mut none = Rels::default();
            self.inline(&mut runs, &mut none, &text.0, &TextProps::default(), None);
            let runs = runs.finish();
            self.stored_bytes = self.stored_bytes.saturating_add(runs.len() + 400);
            self.comments.push(CommentOut {
                author,
                initials,
                date: date.clone(),
                runs,
                parent: (i > 0).then_some(first),
                done: c.resolved,
            });
        }
        let ids: Vec<String> = (first..self.comments.len())
            .map(|i| i.to_string())
            .collect();
        for id in &ids {
            x.empty("w:commentRangeStart", &[("w:id", id)]);
        }
        self.inline(x, rels, &c.text.0, base, style);
        for id in &ids {
            x.empty("w:commentRangeEnd", &[("w:id", id)]);
        }
        for id in &ids {
            x.open("w:r", &[])
                .empty("w:commentReference", &[("w:id", id)])
                .close("w:r");
        }
    }

    /// Writes a place the reader fills in.
    fn control(
        &mut self,
        x: &mut Xml,
        c: &crate::model::Control,
        base: &TextProps,
        extra: RunExtra,
    ) {
        use crate::model::{ControlKind as K, ControlLock};
        let theme = &self.doc.theme;
        let mut props = base.merged(&c.props);
        let (hint, hint_name) = match c.kind {
            K::Checkbox | K::Radio => (String::new(), None),
            kind => self.hint(
                c.placeholder.as_deref(),
                props.lang.as_ref().map(|l| l.0.as_str()),
                match kind {
                    K::Choice | K::Combo => crate::control::Hint::Choice,
                    K::Date => crate::control::Hint::Date,
                    _ => crate::control::Hint::Text,
                },
            ),
        };
        if c.kind.is_tick() {
            // The font that has the boxes.
            props.font = Some(crate::model::FontName("MS Gothic".into()));
        }
        // A bound control shows the value of the data.
        let stored = c.bind.as_ref().and_then(|b| self.stored(b));
        let bound;
        let c = match &stored {
            Some((_, value)) => {
                bound = c.with_value(value.as_deref());
                &bound
            }
            None => c,
        };
        let lang = props.lang.as_ref().or(self.doc.props.lang.as_ref());
        let shown = c.shown(lang.map(|l| l.0.as_str()));
        let empty = shown.is_empty();
        let id = self.id().to_string();
        x.open("w:sdt", &[]).open("w:sdtPr", &[]);
        rpr(x, &props, extra, theme);
        control_head(
            x,
            &ControlHead {
                title: c.title.as_deref(),
                tag: c.tag.as_deref(),
                id: &id,
                lock: c.lock.map(|lock| match lock {
                    ControlLock::Control => "sdtLocked",
                    ControlLock::Content => "contentLocked",
                    ControlLock::Both => "sdtContentLocked",
                }),
                temporary: c.temporary,
                empty,
                hint: hint_name.as_deref(),
                bind: stored.as_ref().map(|(path, _)| path.as_str()),
                parts: false,
                tick: c.kind.is_tick(),
                looks: &c.looks,
            },
            theme,
        );
        match c.kind {
            K::Text if c.multiline => {
                x.empty("w:text", &[("w:multiLine", "1")]);
            }
            K::Text => {
                x.empty("w:text", &[]);
            }
            K::Choice | K::Combo => {
                let name = if c.kind == K::Choice {
                    "w:dropDownList"
                } else {
                    "w:comboBox"
                };
                x.open(name, &[]);
                for o in &c.options {
                    x.empty(
                        "w:listItem",
                        &[("w:displayText", &o.text), ("w:value", &o.value)],
                    );
                }
                x.close(name);
            }
            K::Date => {
                match c.date() {
                    Some(date) => x.open("w:date", &[("w:fullDate", &date)]),
                    None => x.open("w:date", &[]),
                };
                let lang = props
                    .lang
                    .as_ref()
                    .or(self.doc.props.lang.as_ref())
                    .map_or("en-US", |l| l.0.as_str());
                x.val("w:dateFormat", c.date_format());
                x.val("w:lid", lang);
                // In the data a date is written as "2026-01-31".
                let stored = if c.bind.is_some() { "date" } else { "dateTime" };
                x.val("w:storeMappedDataAs", stored);
                x.val("w:calendar", "gregorian");
                x.close("w:date");
            }
            K::Checkbox | K::Radio => {
                let signs = c.kind.signs().map(|s| format!("{:04X}", u32::from(s)));
                x.open("w14:checkbox", &[]);
                x.empty(
                    "w14:checked",
                    &[("w14:val", if c.checked { "1" } else { "0" })],
                );
                x.empty(
                    "w14:checkedState",
                    &[("w14:val", &signs[0]), ("w14:font", "MS Gothic")],
                );
                x.empty(
                    "w14:uncheckedState",
                    &[("w14:val", &signs[1]), ("w14:font", "MS Gothic")],
                );
                x.close("w14:checkbox");
            }
        }
        x.close("w:sdtPr").open("w:sdtContent", &[]);
        if empty {
            // What Word itself says in an empty control, in grey.
            let grey = TextProps {
                color: Some(Color::hex(0x80_80_80).into()),
                ..props
            };
            run_text(x, &hint, &grey, extra, theme);
        } else {
            run_text(x, &shown, &props, extra, theme);
        }
        x.close("w:sdtContent").close("w:sdt");
    }

    /// The words an empty control shows, and the name Word finds them by.
    fn hint(
        &mut self,
        own: Option<&str>,
        lang: Option<&str>,
        kind: crate::control::Hint,
    ) -> (String, Option<String>) {
        let lang = lang.or(self.doc.props.lang.as_ref().map(|l| l.0.as_str()));
        let text = own
            .unwrap_or_else(|| crate::control::hint(lang, kind))
            .to_owned();
        let next = self.hints.len();
        let at = *self.hint_places.entry(text.clone()).or_insert(next);
        if at == next {
            self.hints.push(text.clone());
            self.stored_bytes = self.stored_bytes.saturating_add(text.len() + 600);
        }
        (text, Some(crate::control::hint_name(at)))
    }

    /// Where a bound control finds its value, and the value.
    fn stored(&self, bind: &crate::control::Bind) -> Option<(String, Option<String>)> {
        let store = self.doc.derived.store.as_ref()?;
        store.places.get(bind.serial).cloned()
    }

    /// Writes blocks that were added or taken out, with the marks.
    fn block_change(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        c: &crate::track::BlockChange,
        cx: &BlockCx,
    ) {
        if self.page_break || self.col_break {
            self.flush_breaks(x);
        }
        let start = x.len();
        self.blocks(x, rels, &c.content.0, cx, None);
        self.flush_breaks(x);
        self.mark(x, start, c.deleted, c.author.as_deref(), c.date.as_deref());
    }

    /// The highest number given so far.
    pub fn last_id(&self) -> u32 {
        self.next_id
    }

    /// Puts the marks of tracked changes at the end of a text where Word
    /// can accept and reject them.
    pub fn steady(&mut self, part: String) -> String {
        crate::revision::steady_text(part, &mut || self.id())
    }

    /// Marks what was written from a place on as a tracked change.
    fn mark(
        &mut self,
        x: &mut Xml,
        start: usize,
        deleted: bool,
        author: Option<&str>,
        date: Option<&str>,
    ) {
        let written = x.take_from(start);
        let author = self.signer(author);
        let mark = crate::track::Mark {
            deleted,
            author: &author,
            date,
        };
        let Some(mut nodes) = self.read_back(&written) else {
            return;
        };
        crate::track::blocks(&mut nodes, &mark, &mut || self.id());
        write_nodes(x, &nodes);
    }

    /// Reads XML that was just written.
    fn read_back(&mut self, written: &str) -> Option<Vec<crate::xml::Node>> {
        let limits = crate::xml::XmlLimits {
            max_depth: 4096,
            max_nodes: usize::MAX,
            max_attrs: 256,
        };
        match crate::xml::parse(&format!("<x>{written}</x>"), limits) {
            Ok(root) => Some(root.children),
            // It is the writer's own.
            Err(_) => {
                self.too_large = true;
                None
            }
        }
    }

    /// Writes a piece of text with the look it had before a tracked change.
    fn span_was(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        s: &crate::model::Span,
        was: &crate::track::SpanWas,
        (base, style): (&TextProps, Option<&str>),
        (new, new_style): (&TextProps, Option<&str>),
    ) {
        let mut one = |props: &TextProps, style: Option<&str>| {
            let mut own = Xml::fragment();
            self.inline(&mut own, rels, &s.text.0, props, style);
            own.finish()
        };
        let after = one(new, new_style);
        let before = one(&base.merged(&was.props), style);
        let (Some(mut after), Some(before)) = (self.read_back(&after), self.read_back(&before))
        else {
            return;
        };
        let author = self.signer(was.author.as_deref());
        crate::track::look(&mut after, &before, &mut || {
            crate::track::signature(self.id(), &author, was.date.as_deref())
        });
        write_nodes(x, &after);
    }

    /// Writes a control around blocks.
    fn block_control(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        c: &crate::control::BlockControl,
        cx: &BlockCx,
    ) {
        let hint = self.control_start(x, c, cx);
        let count = c.parts().count();
        let edge = cx.edge;
        for (i, part) in c.parts().enumerate() {
            let cx = &BlockCx {
                edge: edge.at(i == 0, i + 1 == count),
                ..cx.clone()
            };
            if c.items.is_some() {
                self.part_start(x);
            }
            let from = x.len();
            if let Some(hint) = &hint {
                let hint = crate::model::Par {
                    text: crate::model::Inline(vec![Inl::Text(hint.clone())]),
                    props: TextProps {
                        color: Some(Color::hex(0x80_80_80).into()),
                        ..TextProps::default()
                    },
                    ..crate::model::Par::default()
                };
                self.par(x, rels, &hint, cx, None);
                self.after_table = None;
            } else {
                self.blocks(x, rels, &part.0, cx, None);
                self.flush_breaks(x);
                // The control ends in a paragraph, so that it holds
                // something, and no table grows together with the next.
                if x.len() == from || ends_without_paragraph(&part.0) {
                    tiny_par(x);
                    self.bare = false;
                }
            }
            if c.items.is_some() {
                x.close("w:sdtContent").close("w:sdt");
            }
        }
        x.close("w:sdtContent").close("w:sdt");
    }

    /// Opens a control around blocks. Gives what it shows if it is empty.
    fn control_start(
        &mut self,
        x: &mut Xml,
        c: &crate::control::BlockControl,
        cx: &BlockCx,
    ) -> Option<String> {
        use crate::control::BlockLock;
        // A break in front of the control stands in front of it, not in it.
        if self.page_break || self.col_break {
            self.flush_breaks(x);
        }
        let theme = &self.doc.theme;
        let id = self.id().to_string();
        let stored = c.bind.as_ref().and_then(|b| self.stored(b));
        let empty = c.items.is_none() && c.content.0.is_empty();
        let (hint, hint_name) = if empty {
            let lang = cx.text.lang.as_ref().map(|l| l.0.as_str());
            self.hint(c.placeholder.as_deref(), lang, crate::control::Hint::Text)
        } else {
            (String::new(), None)
        };
        x.open("w:sdt", &[]).open("w:sdtPr", &[]);
        control_head(
            x,
            &ControlHead {
                title: c.title.as_deref(),
                tag: c.tag.as_deref(),
                id: &id,
                lock: c.lock.map(|lock| match lock {
                    BlockLock::Control => "sdtLocked",
                    BlockLock::Content | BlockLock::Text => "contentLocked",
                    BlockLock::Both => "sdtContentLocked",
                }),
                temporary: false,
                empty,
                hint: hint_name.as_deref(),
                bind: stored.as_ref().map(|(path, _)| path.as_str()),
                parts: c.items.is_some(),
                tick: false,
                looks: &c.looks,
            },
            theme,
        );
        if c.items.is_some() {
            repeating(x, c.item_title.as_deref(), c.adding);
        } else if c.lock == Some(BlockLock::Text) {
            x.empty("w:group", &[]);
        }
        x.close("w:sdtPr").open("w:sdtContent", &[]);
        empty.then_some(hint)
    }

    /// Opens one of the parts that can be repeated.
    fn part_start(&mut self, x: &mut Xml) {
        x.open("w:sdt", &[]).open("w:sdtPr", &[]);
        x.val("w:id", self.id());
        x.empty("w15:repeatingSectionItem", &[]);
        x.close("w:sdtPr").open("w:sdtContent", &[]);
    }

    /// Whether a style, or one it builds on, says how large letters are.
    fn says_size(&self, name: &str, id: &str) -> bool {
        let mut next = Some(name);
        for _ in 0..16 {
            let Some(style) = next.and_then(|n| self.doc.styles.get(n)) else {
                break;
            };
            if style.props.size.is_some() {
                return true;
            }
            next = style.extends.as_deref();
        }
        let root = self.doc.template().and_then(|t| t.styles.as_ref());
        let Some(root) = root else { return false };
        let style = root
            .elements()
            .find(|e| e.name == "w:style" && e.attr("w:styleId") == Some(id));
        let looks = style.and_then(|s| s.child("w:rPr"));
        looks.is_some_and(|r| r.child("w:sz").is_some())
    }

    /// Writes the reference to a note and stores the note itself.
    fn note(
        &mut self,
        x: &mut Xml,
        note: &crate::model::Note,
        kind: &'static str,
        around: &TextProps,
    ) {
        let footnote = kind == "footnote";
        let (ref_style, text_style) = if footnote {
            ("FootnoteReference", "FootnoteText")
        } else {
            ("EndnoteReference", "EndnoteText")
        };
        let count = if footnote {
            self.footnotes.items.len()
        } else {
            self.endnotes.items.len()
        };
        let id = (count + 1).to_string();
        x.open("w:r", &[]).open("w:rPr", &[]);
        x.val("w:rStyle", ref_style);
        // The number is as large as the text around, unless its style says.
        let name = if footnote {
            "footnote_ref"
        } else {
            "endnote_ref"
        };
        if !self.says_size(name, ref_style)
            && let Some(size) = around.size
        {
            let half = size.0.half_points().clamp(2, 3276);
            x.val("w:sz", half).val("w:szCs", half);
        }
        x.close("w:rPr");
        x.empty(&format!("w:{kind}Reference"), &[("w:id", &id)]);
        x.close("w:r");

        let blocks = &note.content.0;
        let style_key = if footnote { "footnote" } else { "endnote" };
        let cx = BlockCx {
            style: Some(text_style.to_owned()),
            // A note is as wide as the column its mark stands in.
            avail: self.section.column,
            note_size: Some(
                self.doc
                    .styles
                    .get(style_key)
                    .and_then(|s| s.props.size)
                    .unwrap_or(Size(Length::pt(9.0))),
            ),
            ..BlockCx::default()
        };
        let mut inner = Xml::fragment();
        let mut rels = std::mem::take(if footnote {
            &mut self.footnotes.rels
        } else {
            &mut self.endnotes.rels
        });
        // What is pending in the text around does not belong to the note.
        let breaks = (self.page_break, self.col_break);
        (self.page_break, self.col_break) = (false, false);
        let after_table = self.after_table.take();
        let bare = std::mem::take(&mut self.bare);
        if blocks
            .first()
            .is_some_and(|b| matches!(b, Block::Par(_)) || leads(b))
        {
            self.note_mark = Some(kind);
        } else {
            // The number needs a paragraph to stand in.
            inner.open("w:p", &[]).open("w:pPr", &[]);
            inner.val("w:pStyle", text_style).close("w:pPr");
            note_mark(&mut inner, kind);
            inner.close("w:p");
        }
        self.blocks(&mut inner, &mut rels, blocks, &cx, None);
        self.flush_breaks(&mut inner);
        if ends_without_paragraph(blocks) {
            tiny_par(&mut inner);
        }
        self.note_mark = None;
        self.after_table = after_table;
        self.bare = bare;
        (self.page_break, self.col_break) = breaks;
        let notes = if footnote {
            &mut self.footnotes
        } else {
            &mut self.endnotes
        };
        notes.rels = rels;
        let inner = inner.finish();
        notes.items.push(inner);
        self.stored_bytes = self
            .stored_bytes
            .saturating_add(notes.items.last().map_or(0, String::len));
    }

    /// Stores a picture file, once, and gives its relationship in the
    /// part being written.
    fn media(
        &mut self,
        rels: &mut Rels,
        data: &std::sync::Arc<[u8]>,
        format: crate::picture::Format,
    ) -> String {
        let place = data.as_ptr() as usize;
        let index = match self.media_by_place.get(&place) {
            Some(i) if self.media[*i].data.len() == data.len() => *i,
            _ => {
                let index = match self.media_by_content.get(data) {
                    Some(i) => *i,
                    None => {
                        let index = self.media.len();
                        self.media.push(Media {
                            name: format!("media/image{}.{}", index + 1, format.extension()),
                            data: data.clone(),
                            format,
                        });
                        self.media_by_content.insert(data.clone(), index);
                        self.stored_bytes = self.stored_bytes.saturating_add(data.len());
                        self.too_large |= self.stored_bytes > self.max_bytes;
                        index
                    }
                };
                self.media_by_place.insert(place, index);
                index
            }
        };
        rels.add(rel::IMAGE, &self.media[index].name, false)
    }

    /// Writes a picture: in the line, or floating with text around it.
    fn picture(&mut self, x: &mut Xml, rels: &mut Rels, p: &crate::model::Picture) {
        let image = &p.image;
        let room = self.room(&image.place);
        let ((w, h), src) = p.size(room.width, room.height);
        // The line lies half outside the picture.
        let grow = shapes::reach(line_of(&image.stroke), false);
        let (room_w, room_h) = shapes::room_around((w, h), shapes::turn_of(image.rotate), grow);
        let id = self.id().to_string();
        let name = p
            .image
            .name
            .clone()
            .unwrap_or_else(|| format!("Picture {id}"));
        let link = self.leads_to(rels, image.link.as_ref());
        let outer = drawing_start(
            x,
            &image.place,
            &Frame {
                id: &id,
                name: &name,
                alt: image.alt.as_deref().unwrap_or(""),
                decorative: image.decorative,
                link: link.as_deref(),
                size: (Length::pt(w).emu(), Length::pt(h).emu()),
                room: (&room_w, &room_h),
                keeps_shape: true,
                needs: None,
                hull: None,
                drop: 0,
            },
        );
        x.open("a:graphic", &[("xmlns:a", A)]);
        x.open("a:graphicData", &[("uri", PIC)]);
        self.picture_body(x, rels, p, &id, shapes::ALONE, ((w, h), src));
        x.close("a:graphicData").close("a:graphic");
        drawing_end(x, outer, false);
    }

    /// Writes the picture itself: its file, what is cut off, its line.
    fn picture_body(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        p: &crate::model::Picture,
        id: &str,
        at: shapes::At,
        ((w, h), mut src): crate::model::Cut,
    ) {
        use crate::picture::Format;
        let image = &p.image;
        let name = p
            .image
            .name
            .clone()
            .unwrap_or_else(|| format!("Picture {id}"));
        // The files: an SVG goes in next to a bitmap for older programs.
        let (main, svg) = if p.info.format == Format::Svg {
            let bitmap = match &p.fallback {
                Some((data, info)) => self.media(rels, data, info.format),
                None => {
                    let pixel = self
                        .clear_pixel
                        .get_or_insert_with(|| crate::picture::solid_png(1, 1, [0, 0, 0, 0]).into())
                        .clone();
                    self.media(rels, &pixel, Format::Png)
                }
            };
            (bitmap, Some(self.media(rels, &p.data, Format::Svg)))
        } else {
            (self.media(rels, &p.data, p.info.format), None)
        };

        x.open("pic:pic", &[("xmlns:pic", PIC)]);
        x.open("pic:nvPicPr", &[]);
        if at.in_group {
            let link = self.leads_to(rels, image.link.as_ref());
            let own = Said {
                id,
                name: &name,
                alt: image.alt.as_deref().unwrap_or(""),
                decorative: image.decorative,
                link: link.as_deref(),
            };
            said(x, "pic:cNvPr", &own);
        } else {
            x.empty("pic:cNvPr", &[("id", id), ("name", &name)]);
        }
        x.empty("pic:cNvPicPr", &[]);
        x.close("pic:nvPicPr");
        x.open("pic:blipFill", &[]);
        // Thousandths of a percent.
        let shows = image.opacity.filter(|o| *o < 1.0).map(|o| {
            ((o * 100_000.0).round() as i64)
                .clamp(0, 100_000)
                .to_string()
        });
        match &svg {
            None if shows.is_none() => {
                x.empty("a:blip", &[("r:embed", &main)]);
            }
            None => {
                x.open("a:blip", &[("r:embed", &main)]);
                x.empty(
                    "a:alphaModFix",
                    &[("amt", shows.as_deref().unwrap_or("100000"))],
                );
                x.close("a:blip");
            }
            Some(svg) => {
                x.open("a:blip", &[("r:embed", &main)]);
                if let Some(amt) = &shows {
                    x.empty("a:alphaModFix", &[("amt", amt)]);
                }
                x.open("a:extLst", &[]);
                x.open(
                    "a:ext",
                    &[("uri", "{96DAC541-7B7A-43D3-8B79-37D633B846F1}")],
                );
                x.empty(
                    "asvg:svgBlip",
                    &[
                        (
                            "xmlns:asvg",
                            "http://schemas.microsoft.com/office/drawing/2016/SVG/main",
                        ),
                        ("r:embed", svg),
                    ],
                );
                x.close("a:ext").close("a:extLst").close("a:blip");
            }
        }
        // Something of the picture is always left.
        for (a, b) in [(0, 2), (1, 3)] {
            let sum = src[a] + src[b];
            if sum > 0.99 {
                src[a] *= 0.99 / sum;
                src[b] *= 0.99 / sum;
            }
        }
        if src.iter().any(|v| *v > 0.0) {
            // Thousandths of a percent.
            let part = |v: f64| {
                ((v * 100_000.0).round() as i64)
                    .clamp(0, 99_000)
                    .to_string()
            };
            x.empty(
                "a:srcRect",
                &[
                    ("l", &part(src[0])),
                    ("t", &part(src[1])),
                    ("r", &part(src[2])),
                    ("b", &part(src[3])),
                ],
            );
        }
        x.open("a:stretch", &[])
            .empty("a:fillRect", &[])
            .close("a:stretch");
        x.close("pic:blipFill");
        x.open("pic:spPr", &[]);
        let turn = shapes::turn_of(image.rotate).to_string();
        let mut attrs = Vec::new();
        if turn != "0" {
            attrs.push(("rot", turn.as_str()));
        }
        if p.mirror {
            attrs.push(("flipH", "1"));
        }
        x.open("a:xfrm", &attrs);
        x.empty(
            "a:off",
            &[("x", &at.x.to_string()), ("y", &at.y.to_string())],
        );
        let emu = |pt: f64| Length::pt(pt).emu().to_string();
        let (w, h) = (w * at.scale.0, h * at.scale.1);
        x.empty("a:ext", &[("cx", &emu(w)), ("cy", &emu(h))]);
        x.close("a:xfrm");
        x.open("a:prstGeom", &[("prst", "rect")])
            .empty("a:avLst", &[])
            .close("a:prstGeom");
        if let Some(line) = line_of(&image.stroke) {
            let tips = [crate::shape::Tip::None; 2];
            shapes::outline(x, Some(line), 1.0, tips, &self.doc.theme);
        }
        if let Some(t) = p.tilt {
            shapes::in_space(x, t);
        }
        x.close("pic:spPr").close("pic:pic");
    }

    /// Writes a chart: in the line, or floating with text around it.
    fn chart(&mut self, x: &mut Xml, rels: &mut Rels, c: &crate::chart::Chart) {
        use kheru_ooxml::chart::GRAPHIC_URI;
        if c.kind.is_tree() {
            return self.tree(x, rels, c);
        }
        let lang = self.doc.props.lang.as_ref().map(|l| l.0.as_str());
        let (xml, data) = match c.write(&self.doc.theme, lang, "rId1") {
            Ok(parts) => parts,
            Err(e) => {
                self.chart_fault
                    .get_or_insert_with(|| format!("a chart cannot be written: {e}"));
                return;
            }
        };
        // The header of several sections is written for each of them; its
        // chart is stored once.
        let last = self.charts.len().saturating_sub(8);
        let same = self.charts[last..]
            .iter()
            .position(|(x, d)| *x == xml && *d == data)
            .filter(|_| self.in_extra);
        let number = match same {
            Some(i) => last + i + 1,
            None => {
                self.stored_bytes = self.stored_bytes.saturating_add(xml.len() + data.len());
                self.too_large |= self.stored_bytes > self.max_bytes;
                self.charts.push((xml, data));
                self.charts.len()
            }
        };
        let part = rels.add(rel::CHART, &format!("charts/chart{number}.xml"), false);
        let room = self.room(&c.place);
        let (w, h) = c.extent(room.width, room.height);
        let emu = |pt: f64| (pt * 12700.0).round() as i64;
        let id = self.id().to_string();
        let outer = drawing_start(
            x,
            &c.place,
            &Frame {
                id: &id,
                name: &format!("Chart {id}"),
                alt: &c.description(lang),
                decorative: false,
                link: None,
                size: (emu(w), emu(h)),
                room: ("0", "0"),
                keeps_shape: false,
                needs: None,
                hull: None,
                drop: 0,
            },
        );
        x.open("a:graphic", &[("xmlns:a", A)]);
        x.open("a:graphicData", &[("uri", GRAPHIC_URI)]);
        x.empty("c:chart", &[("xmlns:c", GRAPHIC_URI), ("r:id", &part)]);
        x.close("a:graphicData").close("a:graphic");
        drawing_end(x, outer, false);
    }

    /// Writes a sunburst or a treemap, and the same picture for programs that
    /// do not know them.
    fn tree(&mut self, x: &mut Xml, rels: &mut Rels, c: &crate::chart::Chart) {
        use kheru_ooxml::chartex;
        let lang = self.doc.props.lang.as_ref().map(|l| l.0.as_str());
        let template = self.doc.template().and_then(|t| t.styles.as_ref());
        let (_, _, font) = self.styles.letters("Normal", template);
        let font = font.or_else(|| self.doc.theme.body_font.as_ref().map(|f| f.0.clone()));
        let font = font.as_deref().unwrap_or("Calibri");
        let room = self.room(&c.place);
        let (w, h) = c.extent(room.width, room.height);
        let kept = &self.doc.derived.kept;
        let drawn = c.draw_tree(&self.doc.theme, lang, (w, h), font, kept);
        // The same chart is stored once, as for other charts.
        let made = drawn.chart.to_xml("rId1").and_then(|xml| {
            let known = self.tree_parts.iter().find(|(x, _)| *x == xml);
            if let Some((_, name)) = known.filter(|_| self.in_extra) {
                return Ok(name.clone());
            }
            let before: usize = self.trees.parts().map(|(_, p)| p.data.len()).sum();
            let name = drawn.chart.add_to(&mut self.trees, "/word")?;
            let after: usize = self.trees.parts().map(|(_, p)| p.data.len()).sum();
            self.stored_bytes = self.stored_bytes.saturating_add(after - before);
            self.too_large |= self.stored_bytes > self.max_bytes;
            self.tree_parts.push((xml, name.clone()));
            Ok(name)
        });
        let part = match made {
            Ok(name) => name,
            Err(e) => {
                self.chart_fault
                    .get_or_insert_with(|| format!("a chart cannot be written: {e}"));
                return;
            }
        };
        let part = rels.add(chartex::REL, part.trim_start_matches("/word/"), false);
        let emu = |pt: f64| (pt * 12700.0).round() as i64;
        let id = self.id().to_string();
        let alt = c.description(lang);
        let outer = drawing_start(
            x,
            &c.place,
            &Frame {
                id: &id,
                name: &format!("Chart {id}"),
                alt: &alt,
                decorative: false,
                link: None,
                size: (emu(w), emu(h)),
                room: ("0", "0"),
                keeps_shape: false,
                needs: Some("cx1"),
                hull: None,
                drop: 0,
            },
        );
        x.open("a:graphic", &[("xmlns:a", A)]);
        x.open("a:graphicData", &[("uri", chartex::NS_CX)]);
        x.empty("cx:chart", &[("xmlns:cx", chartex::NS_CX), ("r:id", &part)]);
        x.close("a:graphicData").close("a:graphic");
        x.close(outer).close("w:drawing").close("mc:Choice");
        x.open("mc:Fallback", &[]);
        let spec = crate::shape::GroupSpec {
            alt: Some(alt),
            name: Some(format!("Chart {id}")),
            place: c.place.clone(),
            ..Default::default()
        };
        let group = crate::diagram::drawn(&drawn.scene, &self.doc.theme, &drawn.letters, spec);
        let mut inner = Xml::fragment();
        self.group(&mut inner, rels, &group);
        // It stands in the run that is open.
        let inner = inner.finish();
        let inner = inner.strip_prefix("<w:r>").unwrap_or(&inner);
        x.raw(inner.strip_suffix("</w:r>").unwrap_or(inner));
        x.close("mc:Fallback")
            .close("mc:AlternateContent")
            .close("w:r");
    }

    /// Opens what carries the description of a formula: a control that is
    /// not seen, whose title is read aloud. A formula itself has no place
    /// for one.
    fn said_start(&mut self, x: &mut Xml, alt: Option<&str>) -> bool {
        let Some(alt) = alt.map(str::trim).filter(|a| !a.is_empty()) else {
            return false;
        };
        let id = self.id().to_string();
        x.open("w:sdt", &[]).open("w:sdtPr", &[]);
        x.val("w:alias", alt).val("w:id", &id);
        x.empty("w15:appearance", &[("w15:val", "hidden")]);
        x.close("w:sdtPr").open("w:sdtContent", &[]);
        true
    }

    fn said_end(x: &mut Xml, said: bool) {
        if said {
            x.close("w:sdtContent").close("w:sdt");
        }
    }

    /// Writes an equation. Returns whether it ends in a table: an equation
    /// with a number stands in one without lines, the number at its right, and
    /// so does one with a description.
    fn equation(
        &mut self,
        x: &mut Xml,
        e: &Equation,
        formula: &crate::math::Formula,
        cx: &BlockCx,
    ) -> bool {
        let props = formula_props(&cx.text, e.size, e.color);
        let mark = e
            .label
            .as_ref()
            .and_then(|l| self.bookmarks.get(&l.0).cloned());
        let number = self.equations.get(&std::ptr::from_ref(e)).cloned();
        let pattern = e.pattern().and_then(|p| Pattern::parse(p).ok());
        let usual = Size(Length::pt(6.0));
        let par = ParProps {
            above: larger(Some(e.above.unwrap_or(usual)), cx.edge.above),
            below: larger(Some(e.below.unwrap_or(usual)), cx.edge.below),
            ..ParProps::default()
        };
        let theme = &self.doc.theme;
        let write = |x: &mut Xml| {
            x.open("m:oMathPara", &[]).open("m:oMathParaPr", &[]);
            x.empty("m:jc", &[("m:val", "center")]);
            x.close("m:oMathParaPr");
            Formulas::new(x, &props, e.font.as_ref(), true, theme).write(&formula.body);
            x.close("m:oMathPara");
        };
        if e.by_line() {
            self.equation_by_line(x, e, formula, cx);
            return true;
        }
        if !e.in_table() {
            let style = cx.style.clone();
            self.open_par(x, style.as_deref(), &cx.text, &par, cx, None, None);
            if let Some(name) = mark {
                let id = self.bookmark_start(x, &name);
                Self::bookmark_end(x, id);
            }
            write(x);
            x.close("w:p");
            return false;
        }
        self.flush_breaks(x);
        self.after_table = None;
        let number = number.zip(pattern.as_ref());
        // The place for the number, and as much on the other side, so that
        // the formula stands in the middle.
        let signs = number.as_ref().map(|(n, pattern)| {
            let (before, after) = pattern.around();
            before.chars().count() + n.whole().chars().count() + after.chars().count()
        });
        let size = cx.text.size.map_or(11.0, |s| s.0.0);
        let wanted = ((signs.unwrap_or(0) as f64 * 0.62 + 1.0) * size * 20.0).round() as i32;
        let total = cx.avail.max(60);
        let side = wanted.clamp(1, (total / 4).max(1));
        let widths = match signs {
            Some(_) => vec![side, total - 2 * side, side],
            None => vec![total],
        };
        let middle = widths.len() / 2;
        Self::equation_table(x, e, &widths, cx);
        Self::equation_row(x);
        let text = cx.text.clone();
        for (i, w) in widths.into_iter().enumerate() {
            let inner = BlockCx {
                style: cx.style.clone(),
                text: text.clone(),
                avail: w,
                sticky: cx.sticky,
                note_size: cx.note_size,
                ..BlockCx::default()
            };
            x.open("w:tc", &[]).open("w:tcPr", &[]);
            x.empty("w:tcW", &[("w:w", &w.to_string()), ("w:type", "dxa")]);
            x.val("w:vAlign", "center").close("w:tcPr");
            let par = ParProps {
                align: (i == 2).then_some(HAlign::End),
                ..par.clone()
            };
            let style = cx.style.clone();
            self.open_par(x, style.as_deref(), &text, &par, &inner, None, None);
            match (i, &number) {
                (i, _) if i == middle => {
                    if let Some(name) = mark.as_ref().filter(|_| number.is_none()) {
                        let id = self.bookmark_start(x, name);
                        Self::bookmark_end(x, id);
                    }
                    write(x);
                }
                (2, Some((number, pattern))) => {
                    let (before, after) = pattern.around();
                    run_text(x, before, &text, RunExtra::default(), theme);
                    // The label covers the number alone; the reference says
                    // the word before it.
                    let id = mark.as_ref().map(|name| self.bookmark_start(x, name));
                    self.counted(x, number, true, &text, RunExtra::default());
                    if let Some(id) = id {
                        Self::bookmark_end(x, id);
                    }
                    run_text(x, after, &text, RunExtra::default(), theme);
                }
                _ => {}
            }
            x.close("w:p").close("w:tc");
        }
        x.close("w:tr").close("w:tbl");
        self.after_table = Some(After {
            space: 0.0,
            given: false,
        });
        true
    }

    /// Opens the table without lines that an equation stands in.
    fn equation_table(x: &mut Xml, e: &Equation, widths: &[i32], cx: &BlockCx) {
        let total: i32 = widths.iter().sum();
        x.open("w:tbl", &[]).open("w:tblPr", &[]);
        x.empty("w:tblW", &[("w:w", &total.to_string()), ("w:type", "dxa")]);
        if cx.indent != 0 {
            x.empty(
                "w:tblInd",
                &[("w:w", &cx.indent.to_string()), ("w:type", "dxa")],
            );
        }
        x.empty("w:tblLayout", &[("w:type", "fixed")]);
        x.open("w:tblCellMar", &[]);
        for side in ["w:left", "w:right"] {
            x.empty(side, &[("w:w", "0"), ("w:type", "dxa")]);
        }
        x.close("w:tblCellMar");
        x.empty("w:tblLook", &[("w:val", "0000")]);
        // A formula has no place for a description, a table has.
        if let Some(alt) = e.said() {
            x.val("w:tblDescription", alt);
        }
        x.close("w:tblPr").open("w:tblGrid", &[]);
        for w in widths {
            x.empty("w:gridCol", &[("w:w", &w.to_string())]);
        }
        x.close("w:tblGrid");
    }

    /// Opens a row of it.
    fn equation_row(x: &mut Xml) {
        x.open("w:tr", &[]).open("w:trPr", &[]);
        x.empty("w:cantSplit", &[]).close("w:trPr");
    }

    /// Writes an equation line by line: each is a row of a table, and the
    /// columns stand where the lines are aligned with each other.
    fn equation_by_line(
        &mut self,
        x: &mut Xml,
        e: &Equation,
        formula: &crate::math::Formula,
        cx: &BlockCx,
    ) {
        use crate::math::{Math, Table, TextStyle};
        let props = formula_props(&cx.text, e.size, e.color);
        let theme = &self.doc.theme;
        self.flush_breaks(x);
        self.after_table = None;
        let one;
        let (rows, table): (Vec<&[Math]>, Option<&Table>) = match &formula.body {
            Math::Table(t) if t.lines => (t.rows.iter().map(Vec::as_slice).collect(), Some(t)),
            other => {
                one = [other.clone()];
                (vec![&one[..]], None)
            }
        };
        let count = rows.len();
        // What stands at the end of each line: the number and its bookmark,
        // or the words in its place.
        let pattern = e.pattern().and_then(|p| Pattern::parse(p).ok());
        let around = pattern.as_ref().map_or(("(", ")"), |p| p.around());
        let key = std::ptr::from_ref(e);
        let mut ends: Vec<(Option<Number>, Option<&str>, Option<String>)> = Vec::new();
        if e.number_lines {
            let mut numbers = self.equation_lines.get(&key).cloned().unwrap_or_default();
            numbers.resize(count, None);
            for (line, number) in formula.lines.iter().zip(numbers) {
                let mark = line.label.as_ref();
                let mark = mark.and_then(|l| self.bookmarks.get(l).cloned());
                ends.push((number, line.tag.as_deref(), mark));
            }
        } else if let Some(number) = self.equations.get(&key).cloned() {
            let mark = e.label.as_ref();
            let mark = mark.and_then(|l| self.bookmarks.get(&l.0).cloned());
            ends.resize(count - 1, (None, None, None));
            ends.push((Some(number), None, mark));
        }
        ends.resize(count, (None, None, None));
        let signs = ends
            .iter()
            .filter_map(|(number, tag, _)| match (number, tag) {
                (Some(n), _) => Some((around.0.len() + around.1.len(), n.whole().chars().count())),
                (None, Some(tag)) => Some((2, tag.chars().count())),
                (None, None) => None,
            });
        let signs = signs.map(|(a, b)| a + b).max();
        let total = cx.avail.max(60);
        let em = cx.text.size.map_or(11.0, |s| s.0.0) * 20.0;
        let side = signs.map_or(0, |n| {
            (((n as f64 * 0.62 + 1.0) * em).round() as i32).clamp(1, (total / 4).max(1))
        });
        let free = f64::from(total - side);
        // Where the columns end, if the widest lines stand in the middle.
        let em = props.size.map_or(11.0, |s| s.0.0) * 20.0;
        let columns = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
        // Word has at most 63 columns, and narrow ones show nothing.
        let columns = columns.min(40);
        let mut wide = vec![0.0f64; columns];
        for row in &rows {
            for (i, w) in crate::docx::math::widths(row).enumerate() {
                // Room between the pairs, which is also what is left if
                // the letters are wider than was guessed.
                let gap = if i % 2 == 1 || i == 0 {
                    1.2 + 0.15 * w
                } else {
                    1.0
                };
                let i = i.min(columns - 1);
                wide[i] = wide[i].max((w + gap) * em);
            }
        }
        let all: f64 = wide.iter().sum::<f64>().max(1.0);
        let shrink = (free / all).min(1.0);
        let mut at = ((f64::from(total) - all) / 2.0).clamp(0.0, (free - all * shrink).max(0.0));
        let mut widths = Vec::with_capacity(columns + 1);
        let mut from = 0i32;
        for (i, w) in wide.iter().enumerate() {
            at += w * shrink;
            let to = if i + 1 == columns {
                total - side
            } else {
                at.round() as i32
            };
            let to = to.clamp(from + 1, total);
            widths.push(to - from);
            from = to;
        }
        if side > 0 {
            // One column stands in the middle of all.
            if columns == 1 && total > 3 * side {
                widths = vec![side, total - 2 * side];
            }
            widths.push(side);
        }
        let before = usize::from(side > 0 && columns == 1 && total > 3 * side);
        Self::equation_table(x, e, &widths, cx);
        let text = cx.text.clone();
        let usual = Size(Length::pt(6.0));
        let between = Some(Size(Length::pt(1.5)));
        for (at, (row, (number, tag, mark))) in rows.iter().zip(ends).enumerate() {
            let (first, last) = (at == 0, at + 1 == count);
            let extra: f64 = table.map_or(0.0, |t| {
                let extra = t.extra.iter().filter(|(r, ..)| *r == at);
                extra
                    .map(|(_, room, points)| if *points { *room } else { *room * em / 20.0 })
                    .sum()
            });
            let par = ParProps {
                above: if first {
                    larger(Some(e.above.unwrap_or(usual)), cx.edge.above)
                } else {
                    between
                },
                below: if last {
                    larger(Some(e.below.unwrap_or(usual)), cx.edge.below)
                } else {
                    Some(Size(Length::pt((1.5 + extra).clamp(0.0, 1000.0))))
                },
                ..ParProps::default()
            };
            Self::equation_row(x);
            for (i, w) in widths.iter().copied().enumerate() {
                let inner = BlockCx {
                    style: cx.style.clone(),
                    text: text.clone(),
                    avail: w,
                    sticky: if last { cx.sticky } else { !e.breakable },
                    note_size: cx.note_size,
                    ..BlockCx::default()
                };
                x.open("w:tc", &[]).open("w:tcPr", &[]);
                x.empty("w:tcW", &[("w:w", &w.to_string()), ("w:type", "dxa")]);
                x.val("w:vAlign", "center").close("w:tcPr");
                let end = side > 0 && i + 1 == widths.len();
                let column = i.checked_sub(before);
                let (align, jc) = match column {
                    _ if end => (HAlign::End, ""),
                    _ if columns == 1 => (HAlign::Center, "center"),
                    Some(c) if c % 2 == 0 => (HAlign::End, "right"),
                    _ => (HAlign::Start, "left"),
                };
                let par = ParProps {
                    align: Some(align),
                    ..par.clone()
                };
                self.open_par(x, cx.style.as_deref(), &text, &par, &inner, None, None);
                if end {
                    let id = mark.as_ref();
                    if let Some(number) = &number {
                        run_text(x, around.0, &text, RunExtra::default(), theme);
                        let id = id.map(|name| self.bookmark_start(x, name));
                        self.counted(x, number, true, &text, RunExtra::default());
                        if let Some(id) = id {
                            Self::bookmark_end(x, id);
                        }
                        run_text(x, around.1, &text, RunExtra::default(), theme);
                    } else if let Some(tag) = tag {
                        run_text(x, "(", &text, RunExtra::default(), theme);
                        let id = id.map(|name| self.bookmark_start(x, name));
                        run_text(x, tag, &text, RunExtra::default(), theme);
                        if let Some(id) = id {
                            Self::bookmark_end(x, id);
                        }
                        run_text(x, ")", &text, RunExtra::default(), theme);
                    }
                } else if i == before
                    && number.is_none()
                    && tag.is_none()
                    && let Some(name) = &mark
                {
                    let id = self.bookmark_start(x, name);
                    Self::bookmark_end(x, id);
                }
                let cells: &[Math] = match column {
                    _ if end => &[],
                    None => &[],
                    // What is beyond the last column stands in it.
                    Some(c) if c + 1 == columns => row.get(c..).unwrap_or_default(),
                    Some(c) => row.get(c..=c).unwrap_or_default(),
                };
                if !cells.is_empty() {
                    let mut cell = cells.to_vec();
                    if column.is_some_and(|c| c % 2 == 1) {
                        // The sign at the start has something before it, or
                        // it would get no room there.
                        let before = Math::Text("\u{200b}".into(), TextStyle::default());
                        cell.insert(0, before);
                    }
                    let cell = Math::Row(cell);
                    x.open("m:oMathPara", &[]).open("m:oMathParaPr", &[]);
                    x.empty("m:jc", &[("m:val", jc)]).close("m:oMathParaPr");
                    Formulas::new(x, &props, e.font.as_ref(), true, theme).write(&cell);
                    x.close("m:oMathPara");
                }
                x.close("w:p").close("w:tc");
            }
            x.close("w:tr");
        }
        x.close("w:tbl");
        self.after_table = Some(After {
            space: 0.0,
            given: false,
        });
    }

    /// Writes a number that Word counts. One that is not `listed` is found by
    /// no list of figures: Word looks for fields that stand by themselves.
    fn counted(&self, x: &mut Xml, n: &Number, listed: bool, text: &TextProps, extra: RunExtra) {
        let theme = &self.doc.theme;
        let none = || extra;
        // Where fields have no such format, a hidden one counts and the number
        // is text.
        let hidden = n.switch.is_none();
        let mut code = format!(
            "SEQ {}{} {}",
            n.seq,
            if n.repeats { " \\c" } else { "" },
            n.switch.unwrap_or("\\h")
        );
        // In a file that is changed the headings are not known yet.
        let in_file = !self.doc.derived.pieces.is_empty();
        let chapter = if in_file && n.within > 0 {
            Some((format!("STYLEREF {} \\s", n.within), "1".to_owned()))
        } else {
            n.chapter.clone()
        };
        if let Some((code, shown)) = chapter {
            let mut part = Xml::fragment();
            field(&mut part, &code, &shown, false, text, none(), theme);
            run_text(&mut part, ".", text, none(), theme);
            let part = part.finish();
            if in_file {
                let marked = format!("<w:r {WITHIN}=\"{}\">", n.within);
                x.raw(&part.replace("<w:r>", &marked));
            } else {
                x.raw(&part);
            }
        }
        // Where Word would begin anew, it does not look at the number given.
        match n.set.filter(|_| !in_file) {
            Some(set) => code.push_str(&format!(" \\r {set}")),
            None if n.within > 0 && !n.repeats => {
                code.push_str(&format!(" \\s {}", n.within));
            }
            None => {}
        }
        if listed || hidden {
            if hidden {
                tally::unseen_field(x, &code);
                run_text(x, &n.shown, text, none(), theme);
            } else {
                field(x, &code, &n.shown, false, text, none(), theme);
            }
            return;
        }
        let sign = |x: &mut Xml, kind: &str| {
            x.open("w:r", &[]);
            rpr(x, text, none(), theme);
            x.empty("w:fldChar", &[("w:fldCharType", kind)]);
            x.close("w:r");
        };
        sign(x, "begin");
        x.open("w:r", &[]);
        rpr(x, text, none(), theme);
        x.leaf("w:instrText", &[("xml:space", "preserve")], " QUOTE ");
        x.close("w:r");
        field(x, &code, &n.shown, false, text, none(), theme);
        sign(x, "separate");
        run_text(x, &n.shown, text, none(), theme);
        sign(x, "end");
    }

    /// Writes a reference to a labelled element as a field.
    fn reference(&mut self, x: &mut Xml, r: &crate::model::Ref, base: &TextProps, extra: RunExtra) {
        use crate::model::RefForm as S;
        let props = base.merged(&r.props);
        let Some(mark) = self.bookmarks.get(&r.to) else {
            return;
        };
        // A word of its own takes the place of the one that goes with the
        // number.
        let own = r.supplement.as_deref();
        let before = |x: &mut Xml, word: &str| {
            if !word.is_empty() {
                let word = format!("{word}\u{a0}");
                run_text(x, &word, &props, extra, &self.doc.theme);
            }
        };
        let target = self.targets.get(&r.to);
        if !matches!(target, Some(Target::Equation(..))) {
            before(x, own.unwrap_or_default());
        }
        let (code, shown) = match (r.form, target) {
            // A bookmark of the file this goes into: Word knows its number.
            // Until it says it, the words stand there.
            (S::Number, Some(Target::Mark(text))) => (
                format!("REF {mark} \\n \\h"),
                Target::Mark(text.clone()).name(),
            ),
            (S::Normal | S::Text, Some(Target::Mark(text))) if !text.is_empty() => {
                (format!("REF {mark} \\h"), text.clone())
            }
            // The number as it stands at the heading, whole wherever the
            // reference is; Word leaves out a full stop at its end.
            (S::Normal | S::Number, Some(Target::Heading(Some(number), _))) => (
                format!("REF {mark} \\n \\h"),
                number.trim_end_matches('.').to_owned(),
            ),
            (S::Normal | S::Number | S::Text, Some(Target::Figure(_, number, Some(mark))))
                if own.is_some() || r.form == S::Number =>
            {
                (format!("REF {mark} \\h"), number.clone())
            }
            (S::Normal | S::Number | S::Text, Some(Target::Heading(_, text)))
            | (
                S::Normal | S::Number | S::Text,
                Some(Target::Figure(text, ..) | Target::Caption(text)),
            )
            | (S::Text, Some(Target::Text(text))) => (format!("REF {mark} \\h"), text.clone()),
            (S::Normal | S::Number | S::Text, Some(Target::Equation(word, number))) => {
                match own {
                    Some(own) => before(x, own),
                    None if r.form != S::Number => before(x, word),
                    None => {}
                }
                (format!("REF {mark} \\h"), number.clone())
            }
            // What has no text of its own, such as a table, is named by
            // its page.
            (_, target) => {
                if matches!(target, Some(Target::Equation(..))) {
                    before(x, own.unwrap_or_default());
                }
                // Only Word knows the page. Until it fills it in, the name of
                // what is meant stands there: a gap would read as a mistake,
                // and a number as a page.
                let shown = target.map_or_else(|| UNKNOWN.to_owned(), Target::name);
                (format!("PAGEREF {mark} \\h"), shown)
            }
        };
        field(x, &code, &shown, true, &props, extra, &self.doc.theme);
    }

    /// Writes a figure: its content and its caption.
    fn figure(&mut self, x: &mut Xml, rels: &mut Rels, g: &Figure, cx: &BlockCx) {
        let Some(info) = self.figure_info.get(&std::ptr::from_ref(g)).cloned() else {
            return;
        };
        let captioned = g.caption.is_some() || info.number.is_some();
        let above = g.caption_above();
        let edge = cx.edge.with(g.above, g.below);
        let gap = g.gap.filter(|_| captioned);
        // With a space of its own between them, the content and the caption
        // keep none.
        let none = gap.map(|_| Size(Length::ZERO));
        if !captioned
            && let Some(name) = g
                .label
                .as_ref()
                .and_then(|l| self.bookmarks.get(&l.0).cloned())
        {
            // Without a caption the label marks the place of the figure.
            let id = self.bookmark_start(x, &name);
            Self::bookmark_end(x, id);
        }
        if captioned && above {
            let cx = BlockCx {
                edge: edge.at(true, false).with(None, gap),
                ..cx.clone()
            };
            self.caption(x, rels, g, &info, &cx, true);
        }
        let inner = BlockCx {
            sticky: cx.sticky || (captioned && !above),
            edge: Edge {
                above: if captioned && above { none } else { edge.above },
                below: if captioned && !above {
                    none
                } else {
                    edge.below
                },
                keep: edge.keep,
            },
            ..cx.clone()
        };
        self.blocks(x, rels, &g.content.0, &inner, None);
        if captioned && !above {
            self.flush_breaks(x);
            let cx = BlockCx {
                edge: edge.at(false, true).with(gap, None),
                ..cx.clone()
            };
            self.caption(x, rels, g, &info, &cx, false);
        }
    }

    fn caption(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        g: &Figure,
        info: &FigureInfo,
        cx: &BlockCx,
        above: bool,
    ) {
        let par = ParProps {
            sticky: above.then_some(true),
            ..ParProps::default()
        };
        let text = cx.text.clone();
        let outer = BlockCx {
            sticky: false,
            ..cx.clone()
        };
        self.open_par(x, Some("Caption"), &text, &par, &outer, None, None);
        let theme = &self.doc.theme;
        let toc_id = info
            .bookmark
            .as_ref()
            .map(|name| self.bookmark_start(x, name));
        let label = g
            .label
            .as_ref()
            .and_then(|l| self.bookmarks.get(&l.0).cloned());
        // The label covers the name and the number, so that a reference
        // shows "Figure 3"; without a number it covers the caption.
        let label_id = label.map(|name| self.bookmark_start(x, &name));
        let mut label_open = label_id;
        // The number has the looks from around as well.
        let around = g.caption.as_ref().and_then(crate::adapt::dress);
        let before = around.map_or_else(|| text.clone(), |d| text.merged(d));
        if let Some(number) = &info.number {
            run_text(
                x,
                &format!("{} ", info.supplement),
                &before,
                RunExtra::default(),
                theme,
            );
            let mark = info.number_mark.as_deref();
            let alone = mark.map(|name| self.bookmark_start(x, name));
            self.counted(x, number, g.outlined, &before, RunExtra::default());
            if let Some(id) = alone {
                Self::bookmark_end(x, id);
            }
            if let Some(id) = label_open.take() {
                Self::bookmark_end(x, id);
            }
            if g.caption.is_some() {
                run_text(x, ": ", &before, RunExtra::default(), theme);
            }
        }
        if let Some(c) = &g.caption {
            self.inline(x, rels, &c.0, &text, None);
        }
        if let Some(id) = label_open {
            Self::bookmark_end(x, id);
        }
        if let Some(id) = toc_id {
            Self::bookmark_end(x, id);
        }
        x.close("w:p");
    }

    /// The relationship of where something drawn leads. A label without a
    /// bookmark leads nowhere.
    fn leads_to(&self, rels: &mut Rels, link: Option<&crate::model::LinkTo>) -> Option<String> {
        let to = &link?.0;
        let target = match to.strip_prefix('#') {
            Some(label) => format!("#{}", self.bookmarks.get(label)?),
            None => to.clone(),
        };
        Some(rels.add(rel::HYPERLINK, &target, true))
    }

    fn link(&mut self, x: &mut Xml, rels: &mut Rels, link: &Link, base: &TextProps) {
        let props = base.merged(&link.props);
        let mut attrs: Vec<(&str, String)> = Vec::new();
        match link.internal() {
            Some(label) => {
                let Some(name) = self.bookmarks.get(label).cloned() else {
                    // Nothing to point at: the text stays, the link goes.
                    self.inline(x, rels, &link.text.0, &props, None);
                    return;
                };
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
        let around = std::mem::replace(&mut self.in_link, true);
        self.inline(x, rels, &link.text.0, &props, Some("Hyperlink"));
        self.in_link = around;
        x.close("w:hyperlink");
    }

    // -----------------------------------------------------------------------
    // Table of contents
    // -----------------------------------------------------------------------

    fn toc(&mut self, x: &mut Xml, toc: &Toc, cx: &BlockCx) {
        // A list of figures of one kind, or the headings.
        let kind = toc
            .target
            .as_deref()
            .filter(|k| !matches!(*k, "heading" | "headings"));
        let lang = self.doc.props.lang.as_ref().map(|l| l.0.as_str());
        let seq = kind.map(|kind| crate::model::sequence_name(kind, lang));
        let entries: Vec<TocEntry> = match &seq {
            Some(seq) => self
                .figures
                .iter()
                .filter(|f| f.seq == *seq)
                .map(|f| TocEntry {
                    level: 1,
                    number: None,
                    title: f.text.clone(),
                    bookmark: f.bookmark.clone(),
                })
                .collect(),
            None => self
                .toc
                .iter()
                .filter(|e| e.level <= toc.depth)
                .cloned()
                .collect(),
        };
        let instr = match &seq {
            // The sequence the captions of this kind are counted in.
            Some(seq) => format!(" TOC \\h \\z \\c \"{seq}\" "),
            None => format!(" TOC \\o \"1-{}\" \\h \\z \\u ", toc.depth),
        };
        x.open("w:sdt", &[])
            .open("w:sdtPr", &[])
            .open("w:docPartObj", &[]);
        x.val(
            "w:docPartGallery",
            if kind.is_some() {
                "Table of Figures"
            } else {
                "Table of Contents"
            },
        );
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
        let in_file = !self.doc.derived.pieces.is_empty();
        let field_start = |x: &mut Xml| {
            // Marked as out of date: the page numbers are up to Word. The
            // lines have none until then, and no dots that lead to a gap,
            // since other programs show them as they stand here.
            let mut attrs = vec![("w:fldCharType", "begin"), ("w:dirty", "true")];
            if in_file {
                attrs.push((NEW, "toc"));
            }
            x.open("w:r", &[]).empty("w:fldChar", &attrs);
            x.close("w:r").open("w:r", &[]);
            x.leaf("w:instrText", &[("xml:space", "preserve")], &instr);
            x.close("w:r").open("w:r", &[]);
            x.empty("w:fldChar", &[("w:fldCharType", "separate")]);
            x.close("w:r");
        };
        let tab_at = cx.avail.to_string();
        // What a file lists is known once all of it is changed: until then
        // there is a sample of each kind of line.
        let samples: Vec<TocEntry> = (1..=if kind.is_some() { 1 } else { toc.depth })
            .map(|level| TocEntry {
                level,
                number: None,
                title: String::new(),
                bookmark: String::new(),
            })
            .collect();
        let entries = if in_file { samples } else { entries };
        for (i, entry) in entries.iter().enumerate() {
            if self.tick(x) {
                return;
            }
            let style = if kind.is_some() {
                "TableofFigures".to_owned()
            } else {
                format!("TOC{}", entry.level.clamp(1, 9))
            };
            let level = entry.level.to_string();
            let attrs: &[(&str, &str)] = if in_file { &[(LEVEL, &level)] } else { &[] };
            x.open("w:p", attrs)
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
            if in_file {
                x.close("w:p");
                continue;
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
        let avail = match t.role.afloat {
            Some(a) if a.page => self.section.text,
            _ => cx.avail,
        };
        let (mut widths, mut table_width) = column_widths(t, ncols, avail);
        // What reaches beyond its place is wider, and begins further left.
        let reach = t.role.reach;
        let reaches = reach != (0, 0);
        let mut indent = cx.indent;
        if let (true, Some(width), [only]) = (reaches, &mut table_width, &mut widths[..]) {
            let free = (cx.avail - *width).max(0);
            indent += match t.align {
                Some(HAlign::Center) => free / 2,
                Some(HAlign::Right | HAlign::End) => free,
                _ => 0,
            };
            indent -= reach.0;
            *width = width.saturating_add(reach.0 + reach.1).min(31_680);
            *only = *width;
        }
        // In a note a drawing stands in the line and is cut off at the edge of
        // its cell: the strips of a round box are wider than it by its lines.
        let in_note = cx.note_size.is_some();
        let round = t.role.round.as_deref();
        let margin = round.filter(|_| in_note).map_or(0, |r| r.margin());
        if margin > 0 {
            indent -= margin;
            table_width = table_width.map(|w| w + 2 * margin);
        }
        let header_rows = t.header.len();
        x.open("w:tbl", &[]).open("w:tblPr", &[]);
        // The style of tables sets text close together. What only arranges
        // blocks leaves them as they are.
        if let Some(s) = &t.style {
            x.val("w:tblStyle", self.styles.id(&s.0));
        } else if !t.role.plain {
            x.val("w:tblStyle", "TableGrid");
        }
        if let Some(a) = t.role.afloat {
            let gap = ((a.clearance.clamp(0.0, 500.0) * 20.0).round() as i32).to_string();
            let (above, below) = if a.bottom {
                (gap.as_str(), "0")
            } else {
                ("0", gap.as_str())
            };
            x.empty(
                "w:tblpPr",
                &[
                    ("w:leftFromText", "0"),
                    ("w:rightFromText", "0"),
                    ("w:topFromText", above),
                    ("w:bottomFromText", below),
                    ("w:vertAnchor", "margin"),
                    ("w:horzAnchor", if a.page { "margin" } else { "text" }),
                    ("w:tblpXSpec", "left"),
                    ("w:tblpYSpec", if a.bottom { "bottom" } else { "top" }),
                ],
            );
            x.val("w:tblOverlap", "never");
        }
        match table_width {
            Some(w) => x.empty("w:tblW", &[("w:w", &w.to_string()), ("w:type", "dxa")]),
            None => x.empty("w:tblW", &[("w:w", "0"), ("w:type", "auto")]),
        };
        if let Some(align) = t.align.filter(|_| !reaches) {
            x.val(
                "w:jc",
                match align {
                    HAlign::Center => "center",
                    HAlign::Right | HAlign::End => "right",
                    _ => "left",
                },
            );
        }
        if indent != 0 {
            x.empty(
                "w:tblInd",
                &[("w:w", &indent.to_string()), ("w:type", "dxa")],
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
            x.empty("w:tblLayout", &[("w:type", "fixed")]);
        }
        let inset = t.inset.or(t.role.plain.then(Sides::default));
        if let Some(inset) = inset {
            x.open("w:tblCellMar", &[]);
            cell_margins(x, inset);
            x.close("w:tblCellMar");
        }
        let parts = t.parts.clone().unwrap_or_default();
        let of_table = t.style.as_ref().map_or("table", |s| s.0.as_str());
        let there = self.doc.table_parts(of_table);
        let grounds = self.doc.grounds_of_text(of_table);
        let shown = [
            (
                0x20,
                header_rows > 0 && !t.grid && parts.header != Some(false),
            ),
            (0x40, parts.last_row.unwrap_or(there[0])),
            (0x80, parts.first_column.unwrap_or(there[1])),
            (0x100, parts.last_column.unwrap_or(there[2])),
            (0x200, parts.rows == Some(false)),
            (0x400, !parts.columns.unwrap_or(there[3])),
        ];
        let sum: u32 = shown.iter().filter(|(_, on)| *on).map(|(bit, _)| bit).sum();
        let sum = format!("{sum:04X}");
        let [
            first_row,
            last_row,
            first_column,
            last_column,
            no_rows,
            no_columns,
        ] = shown.map(|(_, on)| if on { "1" } else { "0" });
        x.empty(
            "w:tblLook",
            &[
                ("w:val", &sum),
                ("w:firstRow", first_row),
                ("w:lastRow", last_row),
                ("w:firstColumn", first_column),
                ("w:lastColumn", last_column),
                ("w:noHBand", no_rows),
                ("w:noVBand", no_columns),
            ],
        );
        x.close("w:tblPr");
        x.open("w:tblGrid", &[]);
        let sides = (margin > 0).then_some(margin);
        for w in sides.iter().chain(&widths).chain(&sides) {
            x.empty("w:gridCol", &[("w:w", &w.to_string())]);
        }
        x.close("w:tblGrid");

        let rows: Vec<&Row> = t.all_rows().collect();
        let header_line = stroke.as_ref().map(|s| s.lines.header.clone());
        // Word makes the columns as wide as what stands in them.
        let fits = |c: usize, span: usize| {
            let given = t.columns.as_ref().map_or(&[][..], |c| &c.0);
            let mut given = given.iter().skip(c).take(span);
            // The room between two coloured cells is not theirs.
            let between = |w: &Width| t.role.room > 0 && matches!(w, Width::Fixed(_));
            table_width.is_none() && given.all(|w| *w == Width::Auto || span > 1 && between(w))
        };
        // The cells that reach down into further rows, by column.
        let mut above: Vec<Option<&Cell>> = vec![None; ncols];
        let (across, down) = t.gutters();
        let pad = inset.map_or(216, |s| s.left.0.twips() + s.right.0.twips());
        // Word adds the distance from the edges of the cells to the height
        // of a row, where Hieratic means the height with all that is in it.
        let usual_room = match &inset {
            Some(inset) => (inset.top.0.twips(), inset.bottom.0.twips()),
            None => {
                let style = t
                    .style
                    .as_ref()
                    .map_or("TableGrid", |s| self.styles.id(&s.0));
                let template = self.doc.template().and_then(|t| t.styles.as_ref());
                self.styles.cell_room(style, template)
            }
        };
        let room = |cell: Option<&Cell>, row: &Row, (r, c, span): (usize, usize, usize)| {
            let mut own = cell.and_then(|c| c.inset);
            // The room between two rows has none itself.
            if t.role.plain && row.exact_height && row.cells.is_empty() {
                own = Some(Sides::default());
            }
            if across > 0 || down > 0 {
                // Half of the room on each side of it.
                let table_wide = Sides {
                    left: Size(Length::pt(5.4)),
                    right: Size(Length::pt(5.4)),
                    ..Sides::default()
                };
                let mut all = own.or(inset).unwrap_or(table_wide);
                let high = cell.map_or(1, |c| usize::from(c.rowspan));
                let half = |size: &mut Size, room: i32, inside: bool| {
                    if inside {
                        size.0.0 += f64::from(room) / 40.0;
                    }
                };
                half(&mut all.left, across, c > 0);
                half(&mut all.right, across, c + span < ncols);
                half(&mut all.top, down, r > 0);
                half(&mut all.bottom, down, r + high < rows.len());
                own = Some(all);
            }
            own
        };
        let row_parts = t.row_parts();
        for (r, row) in rows.iter().enumerate() {
            // Rows of empty cells are no blocks, but they are work and
            // bytes all the same.
            self.written += ncols;
            if self.tick(x) {
                return;
            }
            let is_header = r < header_rows;
            let body_end = rows.len() - t.role.footer;
            let repeated = t.repeated().filter(|_| !is_header && r < body_end);
            let part = |r: usize| r.checked_sub(header_rows).and_then(|r| row_parts.get(r));
            if let Some(spec) = repeated {
                if r == header_rows {
                    self.rows_start(x, spec);
                }
                if r == header_rows || part(r) != part(r - 1) {
                    self.part_start(x);
                }
            }
            let start = x.len();
            x.open("w:tr", &[]);
            let strip = round.and_then(|round| {
                let (top, bottom) = (round.top() > 0.0, round.bottom() > 0.0);
                let is = (top && r == 0) || (bottom && r + 1 == rows.len());
                is.then_some((round, top && r == 0))
            });
            let wider = if strip.is_some() { margin } else { 0 };
            let mut trpr = Xml::fragment();
            if margin > 0 && strip.is_none() {
                trpr.val("w:gridBefore", 1).val("w:gridAfter", 1);
                let side = [("w:w", &*margin.to_string()), ("w:type", "dxa")];
                trpr.empty("w:wBefore", &side).empty("w:wAfter", &side);
            }
            if !t.breakable || row.breakable == Some(false) {
                trpr.empty("w:cantSplit", &[]);
            }
            if let Some(mut h) = row.height {
                let sides = i32::from(r > 0) + i32::from(r + 1 < rows.len());
                h.0.0 += f64::from(down * sides) / 40.0;
                let (mut top, mut bottom) = (0, 0);
                let mut c = 0;
                while c < ncols {
                    let (cell, span) = match grid[r].get(c) {
                        Some(Slot::Start(i)) => {
                            let cell = &row.cells[usize::from(*i)].0;
                            (Some(cell), usize::from(cell.colspan))
                        }
                        Some(Slot::Continue(w)) => (None, usize::from(*w)),
                        _ => (None, 1),
                    };
                    let (above, below) = room(cell, row, (r, c, span))
                        .map_or(usual_room, |s| (s.top.0.twips(), s.bottom.0.twips()));
                    (top, bottom) = (top.max(above), bottom.max(below));
                    c += span.max(1);
                }
                // An exact height already holds the distance at the top.
                let (rule, added) = if row.exact_height {
                    ("exact", bottom)
                } else {
                    ("atLeast", top.saturating_add(bottom))
                };
                let height = h.0.twips().saturating_sub(added).clamp(20, 31_680);
                trpr.empty(
                    "w:trHeight",
                    &[("w:val", &height.to_string()), ("w:hRule", rule)],
                );
            }
            if is_header && t.repeat.0 {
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
                        let i = usize::from(i);
                        let cell = &row.cells[i].0;
                        let merge = (cell.rowspan > 1).then_some("restart");
                        (Some(cell), usize::from(cell.colspan), merge)
                    }
                    Slot::Continue(w) => (None, usize::from(w).max(1), Some("continue")),
                    Slot::Empty | Slot::Covered => (None, 1, None),
                };
                let span = span.min(ncols - c);
                let width: i32 = widths[c..c + span].iter().sum::<i32>() + 2 * wider;
                x.open("w:tc", &[]).open("w:tcPr", &[]);
                if fits(c, span) {
                    x.empty("w:tcW", &[("w:w", "0"), ("w:type", "auto")]);
                } else {
                    x.empty("w:tcW", &[("w:w", &width.to_string()), ("w:type", "dxa")]);
                }
                if wider > 0 {
                    x.val("w:gridSpan", 3);
                } else if span > 1 {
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
                // Word takes the sides of a cell that spans rows from each
                // of its parts.
                if cell.is_some_and(|c| c.rowspan > 1) {
                    above[c] = cell;
                }
                let spanning = above[c].filter(|_| cell.is_none() && merge.is_some());
                let look = cell.or(spanning);
                let mut borders = Xml::fragment();
                if let Some(s) = look.and_then(|c| c.stroke.as_ref()) {
                    if cell.is_some() {
                        border(&mut borders, "w:top", &s.top, 0, theme);
                    }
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
                let fill = look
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
                // In Word a row of the style goes before a column.
                let of_style = || {
                    let at = [r == 0, r + 1 == rows.len(), c == 0, c + span == ncols];
                    (0..4)
                        .find(|i| shown[*i].1 && at[*i])
                        .and_then(|i| grounds[i])
                };
                if let Some(fill) = fill.or_else(of_style) {
                    shading(x, fill, theme);
                }
                let own_inset = room(cell, row, (r, c, span));
                if let Some(inset) = own_inset {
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
                        if text.size.is_none() {
                            text.size = cx.note_size;
                        }
                        if is_header && !t.grid && t.style.is_none() && text.is_bold().is_none() {
                            text.bold = Some(true);
                        }
                        let own_pad =
                            own_inset.map_or(pad, |s| s.left.0.twips() + s.right.0.twips());
                        let inner = BlockCx {
                            style: None,
                            text,
                            align: cell.align.or(t.column_align.get(c).copied()),
                            gap: t.role.gap,
                            note_size: None,
                            sticky: cx.sticky || t.role.sticky || row.header.is_some(),
                            indent: 0,
                            avail: (width - own_pad).max(20),
                            list: None,
                            tight: false,
                            markers: Vec::new(),
                            tabs: None,
                            flush_end: t.role.plain,
                            edge: Edge {
                                keep: t.role.round.as_ref().is_some_and(|r| r.bottom() > 0.0),
                                ..Edge::default()
                            },
                            cell: table_width.is_some().then(|| of_table.to_owned()),
                        };
                        if let Some((round, top)) = strip {
                            self.strip(x, rels, round, top, width - 2 * wider, in_note);
                            x.close("w:tc");
                            c += span;
                            continue;
                        }
                        let breaks = (self.page_break, self.col_break);
                        self.page_break = false;
                        self.col_break = false;
                        self.after_table = None;
                        self.bare = false;
                        let ground = self.ground;
                        self.ground = fill.or(ground);
                        self.blocks(x, rels, &cell.content.0, &inner, None);
                        self.ground = ground;
                        self.after_table = None;
                        (self.page_break, self.col_break) = breaks;
                        // A cell ends with a paragraph.
                        if ends_without_paragraph(&cell.content.0) {
                            if t.role.plain && !cell.content.0.is_empty() {
                                tiny_par(x);
                            } else if t.role.plain {
                                // Room to write, and no more.
                                x.open("w:p", &[]).open("w:pPr", &[]);
                                x.empty("w:spacing", &[("w:after", "0")]);
                                x.close("w:pPr").close("w:p");
                            } else {
                                x.empty("w:p", &[]);
                            }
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
            if let Some(c) = &row.change {
                let (author, date) = (c.by.author.as_deref(), c.by.date.as_deref());
                self.mark(x, start, c.deleted, author, date);
            }
            if repeated.is_some() {
                if part(r) != part(r + 1) {
                    x.close("w:sdtContent").close("w:sdt");
                }
                if r + 1 == body_end {
                    x.close("w:sdtContent").close("w:sdt");
                }
            }
        }
        x.close("w:tbl");
    }

    /// Opens the control around the rows of a table.
    fn rows_start(&mut self, x: &mut Xml, spec: &crate::control::RepeatRows) {
        let id = self.id().to_string();
        let stored = spec.bind.as_ref().and_then(|b| self.stored(b));
        x.open("w:sdt", &[]).open("w:sdtPr", &[]);
        control_head(
            x,
            &ControlHead {
                title: spec.title.as_deref(),
                tag: spec.tag.as_deref(),
                id: &id,
                lock: None,
                temporary: false,
                empty: false,
                hint: None,
                bind: stored.as_ref().map(|(path, _)| path.as_str()),
                parts: true,
                tick: false,
                looks: &spec.looks,
            },
            &self.doc.theme,
        );
        repeating(x, spec.item_title.as_deref(), spec.adding);
        x.close("w:sdtPr").open("w:sdtContent", &[]);
    }
}

/// The space wanted below a table.
#[derive(Debug, Clone, Copy)]
struct After {
    /// In points.
    space: f64,
    /// Whether the document asks for it, or it is only the usual one.
    given: bool,
}

/// The first block of a control or of a tracked change.
fn first_inside(block: &Block) -> Option<&Block> {
    match block {
        Block::Control(c) => c.parts().next()?.0.first(),
        Block::Change(c) => c.content.0.first(),
        _ => None,
    }
}

/// Whether a control or a tracked change starts with a table.
fn starts_with_table(block: &Block) -> bool {
    first_inside(block).is_some_and(|b| matches!(b, Block::Table(_)) || starts_with_table(b))
}

/// Whether a block is a control or a tracked change that starts with a
/// paragraph.
fn leads(block: &Block) -> bool {
    match first_inside(block) {
        Some(Block::Par(_)) => true,
        Some(inner) => leads(inner),
        None => false,
    }
}

fn write_nodes(x: &mut Xml, nodes: &[crate::xml::Node]) {
    let mut out = String::new();
    for node in nodes {
        if let crate::xml::Node::Element(e) = node {
            e.write(&mut out);
        }
    }
    x.raw(&out);
}

/// What the controls have in common.
struct ControlHead<'a> {
    title: Option<&'a str>,
    tag: Option<&'a str>,
    id: &'a str,
    lock: Option<&'static str>,
    temporary: bool,
    /// Whether it shows its placeholder.
    empty: bool,
    /// The name of the words it shows while it is empty.
    hint: Option<&'a str>,
    /// Where its value is in the data.
    bind: Option<&'a str>,
    /// Whether the data are those of parts that repeat.
    parts: bool,
    /// Whether it is a box to tick.
    tick: bool,
    looks: &'a crate::control::Looks,
}

/// Writes the properties that come before the kind of a control.
fn control_head(x: &mut Xml, head: &ControlHead, theme: &crate::model::Theme) {
    use crate::control::{ControlFrame, DATA, STORE};
    if let Some(title) = head.title {
        x.val("w:alias", title);
    }
    if let Some(tag) = head.tag {
        x.val("w:tag", tag);
    }
    x.val("w:id", head.id);
    if let Some(lock) = head.lock {
        x.val("w:lock", lock);
    }
    if let Some(hint) = head.hint {
        x.open("w:placeholder", &[])
            .val("w:docPart", hint)
            .close("w:placeholder");
    }
    if head.temporary {
        x.empty("w:temporary", &[]);
    }
    if head.empty {
        x.empty("w:showingPlcHdr", &[]);
    }
    if let Some(path) = head.bind {
        let (name, path) = if head.parts {
            // All parts, not the first one.
            ("w15:dataBinding", format!("{path}/ns0:item"))
        } else if head.tick {
            // The same for Word, under a name LibreOffice does not know: it
            // would show the word "true" in place of the tick.
            ("w15:dataBinding", path.to_owned())
        } else {
            ("w:dataBinding", path.to_owned())
        };
        x.empty(
            name,
            &[
                ("w:prefixMappings", &format!("xmlns:ns0='{DATA}' ")),
                ("w:xpath", &path),
                ("w:storeItemID", STORE),
            ],
        );
    }
    if let Some(color) = head.looks.frame_color {
        x.val("w15:color", color.hex_string(theme));
    }
    match head.looks.frame {
        ControlFrame::Box => {}
        ControlFrame::Tags => {
            x.empty("w15:appearance", &[("w15:val", "tags")]);
        }
        ControlFrame::None => {
            x.empty("w15:appearance", &[("w15:val", "hidden")]);
        }
    }
}

/// Says that the parts of a control can be repeated.
fn repeating(x: &mut Xml, item: Option<&str>, adding: bool) {
    x.open("w15:repeatingSection", &[]);
    if let Some(item) = item {
        x.empty("w15:sectionTitle", &[("w:val", item)]);
    }
    if !adding {
        x.empty("w15:doNotAllowInsertDeleteSection", &[("w:val", "1")]);
    }
    x.close("w15:repeatingSection");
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
        Some(Block::Terms(t)) => t.items.last().is_none_or(|i| ends_without_paragraph(&i.0)),
        Some(Block::Quote(q)) => q.attribution.is_none() && ends_without_paragraph(&q.content.0),
        Some(Block::Section(s)) => ends_without_paragraph(&s.content.0),
        Some(Block::Change(c)) => ends_without_paragraph(&c.content.0),
        Some(Block::Equation(e, _)) => e.in_table(),
        Some(Block::Figure(g)) => !caption_below(g) && ends_without_paragraph(&g.content.0),
        Some(_) => false,
    }
}

/// Whether a figure has a caption, and it stands under the content.
fn caption_below(g: &Figure) -> bool {
    (g.caption.is_some() || g.number_format().is_some()) && !g.caption_above()
}

/// Word takes a formula that is alone in its paragraph for one on a line of
/// its own, and sets it large and in the middle. A sign without room beside
/// it keeps it what it is: text.
fn keep_in_line(x: &mut Xml, items: &[Inl]) {
    /// Whether there is a formula, or `None` if there is something else.
    fn alone(items: &[Inl]) -> Option<bool> {
        items.iter().try_fold(false, |found, item| match item {
            Inl::Math(..) => Some(true),
            Inl::Text(t) if t.trim().is_empty() => Some(found),
            Inl::Span(s) => alone(&s.text.0).map(|f| found || f),
            Inl::Link(l) => alone(&l.text.0).map(|f| found || f),
            _ => None,
        })
    }
    if alone(items) == Some(true) {
        x.open("w:r", &[]);
        x.leaf("w:t", &[], "\u{200b}").close("w:r");
    }
}

/// The look of a formula: that of the text around, and what it says itself.
fn formula_props(base: &TextProps, size: Option<Size>, color: Option<Color>) -> TextProps {
    base.merged(&TextProps {
        size,
        color: color.map(Into::into),
        ..TextProps::default()
    })
}

/// An empty paragraph one point high.
/// The number of a note at the start of its text, and a space after it.
fn note_mark(x: &mut Xml, kind: &str) {
    let (style, mark) = if kind == "footnote" {
        ("FootnoteReference", "w:footnoteRef")
    } else {
        ("EndnoteReference", "w:endnoteRef")
    };
    x.open("w:r", &[]).open("w:rPr", &[]);
    x.val("w:rStyle", style).close("w:rPr");
    x.empty(mark, &[]).close("w:r");
    x.open("w:r", &[])
        .leaf("w:t", &[("xml:space", "preserve")], " ")
        .close("w:r");
}

fn tiny_par(x: &mut Xml) {
    gap_par(x, 1.0);
}

/// A paragraph without text that is too low to be seen.
pub(super) fn thin_par(x: &mut Xml) {
    x.open("w:p", &[]).open("w:pPr", &[]);
    // Nothing the style of plain text brings shows.
    x.empty("w:suppressLineNumbers", &[]);
    x.open("w:pBdr", &[]);
    for side in ["w:top", "w:left", "w:bottom", "w:right"] {
        x.empty(side, &[("w:val", "nil")]);
    }
    x.close("w:pBdr");
    x.empty(
        "w:shd",
        &[("w:val", "clear"), ("w:color", "auto"), ("w:fill", "auto")],
    );
    x.empty(
        "w:spacing",
        &[
            ("w:before", "0"),
            ("w:after", "0"),
            ("w:line", "1"),
            ("w:lineRule", "exact"),
        ],
    );
    x.open("w:rPr", &[]).empty("w:sz", &[("w:val", "2")]);
    x.close("w:rPr").close("w:pPr").close("w:p");
}

/// A paragraph without text, this many points high.
fn gap_par(x: &mut Xml, height: f64) {
    gap_par_with(x, height, false, |_| {});
}

/// The same with something in it, which stays on the page of what follows if
/// it is `sticky`.
fn gap_par_with(x: &mut Xml, height: f64, sticky: bool, inner: impl FnOnce(&mut Xml)) {
    let line = Length::pt(height.max(1.0)).twips().to_string();
    x.open("w:p", &[]).open("w:pPr", &[]);
    if sticky {
        x.empty("w:keepNext", &[]);
    }
    x.empty(
        "w:spacing",
        &[
            ("w:before", "0"),
            ("w:after", "0"),
            ("w:line", &line),
            ("w:lineRule", "exact"),
        ],
    );
    x.close("w:pPr");
    inner(x);
    x.close("w:p");
}

pub(super) fn cell_margins(x: &mut Xml, inset: Sides<Size>) {
    for (name, v) in [
        ("w:top", inset.top),
        ("w:left", inset.left),
        ("w:bottom", inset.bottom),
        ("w:right", inset.right),
    ] {
        x.empty(
            name,
            &[
                ("w:w", &v.0.twips().min(31_680).to_string()),
                ("w:type", "dxa"),
            ],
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
    // A share is one of what the columns have, without the room between
    // them.
    let shared = |base: i32| f64::from((base - t.role.room).max(0));
    let fixed_sum = |base: i32| -> i32 {
        specs
            .iter()
            .map(|w| match w {
                Width::Fixed(l) => l.twips(),
                Width::Ratio(r) => (shared(base) * r).round() as i32,
                _ => 0,
            })
            .sum()
    };
    // Without a width of its own, a table of shares takes them of the text
    // and has the room between them on top.
    let grown = avail + t.role.room;
    let table_width = match t.width {
        Some(Width::Auto) => None,
        Some(Width::Fixed(l)) => Some(l.twips()),
        Some(Width::Ratio(r)) => Some((f64::from(avail) * r).round() as i32),
        Some(Width::Fraction(_)) => Some(avail),
        None if flexible => Some(avail),
        None => Some(fixed_sum(grown)),
    };
    // The room between the columns is not theirs to share.
    let across = t.gutters().0;
    let between = across * (ncols as i32 - 1);
    let grows = t.width.is_none() && !flexible;
    let table_width = table_width.map(|w| if grows { w } else { w - between });
    let base = table_width
        .unwrap_or(avail - between)
        .clamp(ncols as i32 * 100, 31_680);
    let rest = (base - fixed_sum(base)).max(0);
    // Beside columns that take shares, the others are as wide as what they
    // hold.
    let hug = hugging(t, &specs, rest);
    let rest = (rest - hug.iter().flatten().sum::<i32>()).max(0);
    let shares: f64 = specs
        .iter()
        .map(|w| match w {
            Width::Auto if !hug.is_empty() => 0.0,
            Width::Auto => 1.0,
            Width::Fraction(f) => *f,
            _ => 0.0,
        })
        .sum();
    let mut widths: Vec<i32> = specs
        .iter()
        .enumerate()
        .map(|(c, w)| {
            let v = match w {
                Width::Auto if let Some(Some(wide)) = hug.get(c) => *wide,
                Width::Fixed(l) => l.twips(),
                Width::Ratio(r) => (shared(if grows { grown } else { base }) * r).round() as i32,
                Width::Auto if shares > 0.0 => (f64::from(rest) / shares).round() as i32,
                Width::Fraction(f) if shares > 0.0 => (f64::from(rest) * f / shares).round() as i32,
                _ => 0,
            };
            // A column may be there only for the room between two others.
            v.max(if matches!(w, Width::Fixed(_)) {
                20
            } else {
                100
            })
        })
        .collect();
    for (i, w) in widths.iter_mut().enumerate() {
        let sides = i32::from(i > 0) + i32::from(i + 1 < ncols);
        *w = w.saturating_add(across * sides / 2);
    }
    let base = base + between;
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
        let flexible = specs.iter().rposition(|w| {
            matches!(w, Width::Fraction(_)) || (hug.is_empty() && *w == Width::Auto)
        });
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

/// How wide the columns without a width are beside some that take shares of
/// the room, in twips: as wide as what they hold, as far as that can be told
/// from its letters. Empty if no column takes shares.
fn hugging(t: &Table, specs: &[Width], rest: i32) -> Vec<Option<i32>> {
    let shares = specs.iter().any(|w| matches!(w, Width::Fraction(_)));
    let count = specs.iter().filter(|w| **w == Width::Auto).count();
    if !shares || count == 0 {
        return Vec::new();
    }
    let size = t.props.size.map_or(11.0, |s| s.0.0);
    let usual = t.inset.map_or(2.0 * 5.4, |s| s.left.0.0 + s.right.0.0);
    // What the letters of a font that is not known take more, and the lines.
    let room = |text: f64| text * 1.08 + 2.0;
    let mut wants: Vec<Option<f64>> = specs
        .iter()
        .map(|w| (*w == Width::Auto).then_some(0.0))
        .collect();
    for (slots, row) in t.layout().0.iter().zip(t.all_rows()) {
        for (c, slot) in slots.iter().enumerate() {
            let (Slot::Start(i), Some(Some(want))) = (slot, wants.get_mut(c)) else {
                continue;
            };
            let cell = &row.cells[usize::from(*i)].0;
            if cell.colspan > 1 {
                continue;
            }
            let size = cell.props.size.map_or(size, |s| s.0.0);
            let sides = cell.inset.map_or(usual, |s| s.left.0.0 + s.right.0.0);
            let text = crate::shape::content_width(&cell.content.0, size);
            *want = want.max(room(text) + sides);
        }
    }
    // The columns with shares keep some room. What is too wide for the rest
    // gives way, the widest first.
    let mut left = f64::from(rest) / 20.0 * (1.0 - 0.25 / count as f64).min(0.85);
    let mut order: Vec<usize> = (0..wants.len()).filter(|c| wants[*c].is_some()).collect();
    order.sort_by(|a, b| {
        wants[*a]
            .partial_cmp(&wants[*b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for (n, c) in order.iter().enumerate() {
        let most = left / (order.len() - n) as f64;
        if let Some(want) = &mut wants[*c] {
            *want = want.min(most);
            left -= *want;
        }
    }
    wants
        .into_iter()
        .map(|w| w.map(|w| (w * 20.0).ceil() as i32))
        .collect()
}

/// Writes the number of the page or of all pages.
fn page_number(
    x: &mut Xml,
    name: &str,
    written: Option<&crate::model::PageNumberingSpec>,
    props: &TextProps,
    extra: RunExtra,
    theme: &crate::model::Theme,
) {
    let Some(n) = written else {
        return field(x, name, "1", false, props, extra, theme);
    };
    let (before, after, end) = &n.around;
    run_text(x, before, props, extra, theme);
    let code = format!("{name} {}", n.counter.switch().unwrap_or_default());
    let shown = n.counter.format(1);
    field(x, &code, &shown, false, props, extra, theme);
    run_text(x, after, props, extra, theme);
    if let Some(end) = end {
        field(x, "NUMPAGES", "1", false, props, extra, theme);
        run_text(x, end, props, extra, theme);
    }
}

/// Writes text with a line over it. Word has no such look, but a field that
/// draws a line around a text at the sides one names. A field stays in one
/// line, so every word has its own, with the space after it.
fn overlined(
    x: &mut Xml,
    text: &str,
    props: &TextProps,
    extra: RunExtra,
    theme: &crate::model::Theme,
) {
    let mut plain = props.clone();
    plain.finer.overline = None;
    // Spaces may be wider than the letters tell.
    let wider = plain.finer.word_spacing.take().map(|room| {
        let usual = props.tracking.map_or(0.0, |t| t.0);
        let mut wide = plain.clone();
        wide.tracking = Some(Length::pt(usual + room.extra(props.size.map(|s| s.0.0))));
        wide
    });
    let wider = wider.as_ref();
    for line in text.split_inclusive(['\t', '\n', '\r']) {
        let words = line.trim_end_matches(['\t', '\n', '\r']);
        let mut part = String::new();
        for word in words.split_inclusive(' ') {
            if part.chars().count() + word.chars().count() > LONGEST_OVERLINED && !part.is_empty() {
                over_part(x, &part, &plain, wider, extra, theme);
                part.clear();
            }
            part.push_str(word);
        }
        over_part(x, &part, &plain, wider, extra, theme);
        run_text(x, &line[words.len()..], &plain, extra, theme);
    }
}

/// How many signs stand under one line at most: such a piece is not broken.
const LONGEST_OVERLINED: usize = 32;

/// Writes a piece of text in a field that draws a line over it. Comma or
/// semicolon part what is in the brackets, and which of them it is depends on
/// the settings of the computer: signs that look the same take their places.
/// What the field shows in other programs keeps the text as it is.
fn over_part(
    x: &mut Xml,
    text: &str,
    props: &TextProps,
    wider: Option<&TextProps>,
    extra: RunExtra,
    theme: &crate::model::Theme,
) {
    let signs: Vec<char> = text.chars().collect();
    // A field holds no more than some hundred signs.
    for part in signs.chunks(100) {
        let mut code = String::from("EQ \\x \\to(");
        // Word measures a bracket or a backslash after a backslash wrongly.
        // Brackets that belong together may stand as they are.
        let mut open = 0_i32;
        let paired = part.iter().all(|c| {
            open += i32::from(*c == '(') - i32::from(*c == ')');
            open >= 0
        }) && open == 0;
        for c in part {
            match c {
                '(' if !paired => code.push('\u{2768}'),
                ')' if !paired => code.push('\u{2769}'),
                '\\' => code.push('\u{2216}'),
                ',' => code.push('\u{201a}'),
                ';' => code.push('\u{37e}'),
                c => code.push(*c),
            }
        }
        code.push(')');
        let shown: String = part.iter().collect();
        let Some(wider) = wider else {
            field(x, &code, &shown, false, props, extra, theme);
            continue;
        };
        let mark = |x: &mut Xml, kind: &str| {
            x.open("w:r", &[]);
            rpr(x, props, extra, theme);
            x.empty("w:fldChar", &[("w:fldCharType", kind)]);
            x.close("w:r");
        };
        let start = code.len() - code.trim_start_matches("EQ \\x \\to(").len();
        mark(x, "begin");
        for (text, name) in [(code.as_str(), "w:instrText"), (shown.as_str(), "w:t")] {
            let mut rest = text;
            if name == "w:t" {
                mark(x, "separate");
            } else {
                let (head, tail) = text.split_at(start);
                code_run(x, name, head, props, extra, theme);
                rest = tail;
            }
            for piece in rest.split_inclusive(' ') {
                let word = piece.trim_end_matches(' ');
                code_run(x, name, word, props, extra, theme);
                code_run(x, name, &piece[word.len()..], wider, extra, theme);
            }
        }
        mark(x, "end");
    }
}

/// One run of a field: a piece of its code, or of what it shows.
fn code_run(
    x: &mut Xml,
    name: &str,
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
    x.leaf(name, &[("xml:space", "preserve")], text);
    x.close("w:r");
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
    if props.case == Some(Case::Lower) {
        let props = TextProps {
            case: Some(Case::Normal),
            ..props.clone()
        };
        return run_text(x, &text.to_lowercase(), &props, extra, theme);
    }
    if props.finer.overline == Some(crate::finer::Overline(true)) {
        return overlined(x, text, props, extra, theme);
    }
    if let Some(room) = props.finer.word_spacing {
        let mut plain = props.clone();
        plain.finer.word_spacing = None;
        let mut wide = plain.clone();
        let extra_room = room.extra(props.size.map(|s| s.0.0));
        let usual = props.tracking.map_or(0.0, |t| t.0);
        wide.tracking = Some(Length::pt(usual + extra_room));
        for piece in text.split_inclusive(' ') {
            let word = piece.trim_end_matches(' ');
            run_text(x, word, &plain, extra, theme);
            run_text(x, &piece[word.len()..], &wide, extra, theme);
        }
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
/// Writes a field: its code, and what it shows until Word works it out.
/// A field marked `dirty` is worked out when Word opens the document.
pub fn field(
    x: &mut Xml,
    code: &str,
    shown: &str,
    dirty: bool,
    props: &TextProps,
    extra: RunExtra,
    theme: &crate::model::Theme,
) {
    // The long form with separate runs, as Word writes it itself: it
    // is worked out anew on every page of a header.
    let mut begin = vec![("w:fldCharType", "begin")];
    if dirty {
        begin.push(("w:dirty", "true"));
    }
    x.open("w:r", &[]);
    rpr(x, props, extra, theme);
    x.empty("w:fldChar", &begin).close("w:r");
    x.open("w:r", &[]);
    rpr(x, props, extra, theme);
    x.leaf(
        "w:instrText",
        &[("xml:space", "preserve")],
        &format!(" {code} "),
    );
    x.close("w:r");
    // A field without a result has no separator either: Word shows
    // stray letters of the code on the first page otherwise.
    if !shown.is_empty() {
        x.open("w:r", &[]);
        rpr(x, props, extra, theme);
        x.empty("w:fldChar", &[("w:fldCharType", "separate")])
            .close("w:r");
        x.open("w:r", &[]);
        rpr(x, props, extra, theme);
        x.leaf("w:t", &[("xml:space", "preserve")], shown);
        x.close("w:r");
    }
    x.open("w:r", &[]);
    rpr(x, props, extra, theme);
    x.empty("w:fldChar", &[("w:fldCharType", "end")])
        .close("w:r");
}

/// The width of a column and the height of the text area of a page setup,
/// in twips.
/// The namespace of pictures.
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

/// The line, if there is one.
fn line_of(stroke: &Stroke) -> Option<&crate::values::Line> {
    match stroke {
        Stroke::Line(l) => Some(l),
        _ => None,
    }
}

/// The DrawingML namespace.
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// What something drawn says about itself.
struct Said<'a> {
    id: &'a str,
    name: &'a str,
    alt: &'a str,
    decorative: bool,
    /// The relationship of where a click leads.
    link: Option<&'a str>,
}

/// Writes what something drawn says about itself.
fn said(x: &mut Xml, tag: &str, s: &Said) {
    let mut attrs = vec![("id", s.id), ("name", s.name)];
    if !s.alt.is_empty() && !s.decorative {
        attrs.push(("descr", s.alt));
    }
    if s.link.is_none() && !s.decorative {
        x.empty(tag, &attrs);
        return;
    }
    x.open(tag, &attrs);
    if let Some(link) = s.link {
        x.empty("a:hlinkClick", &[("xmlns:a", A), ("r:id", link)]);
    }
    if s.decorative {
        // Passed over by screen readers.
        x.open("a:extLst", &[("xmlns:a", A)]);
        x.open(
            "a:ext",
            &[("uri", "{C183D7F6-B498-43B3-948B-1728B52AA6E4}")],
        );
        x.empty(
            "adec:decorative",
            &[
                (
                    "xmlns:adec",
                    "http://schemas.microsoft.com/office/drawing/2017/decorative",
                ),
                ("val", "1"),
            ],
        );
        x.close("a:ext").close("a:extLst");
    }
    x.close(tag);
}

impl<'a> Frame<'a> {
    fn said(&self) -> Said<'a> {
        Said {
            id: self.id,
            name: self.name,
            alt: self.alt,
            decorative: self.decorative,
            link: self.link,
        }
    }
}

/// What the frame around something drawn says.
struct Frame<'a> {
    id: &'a str,
    name: &'a str,
    alt: &'a str,
    decorative: bool,
    /// The relationship of where a click leads.
    link: Option<&'a str>,
    /// The width and the height in EMU.
    size: (i64, i64),
    /// The room around it across and down, in EMU.
    room: (&'a str, &'a str),
    /// Whether it keeps its shape when it is made larger or smaller by hand.
    keeps_shape: bool,
    /// What a program has to know to show it, if that is not told by the
    /// file format itself. Others pass it over.
    needs: Option<&'a str>,
    /// The outline text keeps to if it stands close, in shares of the size.
    hull: Option<&'a [(f64, f64)]>,
    /// How far it stands below the line of the text, in half points.
    drop: i64,
}

/// Closes what [`drawing_start`] opened.
fn drawing_end(x: &mut Xml, outer: &str, needs: bool) {
    x.close(outer).close("w:drawing");
    if needs {
        x.close("mc:Choice").close("mc:AlternateContent");
    }
    x.close("w:r");
}

/// Opens the run and the drawing that hold a picture or a chart, and says
/// where it stands. Gives the element to close before `w:drawing`.
fn drawing_start(x: &mut Xml, place: &crate::model::Floating, f: &Frame) -> &'static str {
    use crate::model::{Place, Wrap, WrapSide, XFrom, YFrom};
    let id = f.id;
    let floats = place.floats();
    let outer = if floats { "wp:anchor" } else { "wp:inline" };
    x.open("w:r", &[]);
    if f.drop != 0 {
        x.open("w:rPr", &[]);
        x.empty("w:position", &[("w:val", &(-f.drop).to_string())]);
        x.close("w:rPr");
    }
    if let Some(needs) = f.needs {
        x.open("mc:AlternateContent", &[]);
        if needs == "cx1" {
            let known = kheru_ooxml::chartex::NS_NEEDED;
            x.open("mc:Choice", &[("xmlns:cx1", known), ("Requires", needs)]);
        } else {
            x.open("mc:Choice", &[("Requires", needs)]);
        }
    }
    x.open("w:drawing", &[]);
    if floats {
        let wrap = place.wrap.unwrap_or(Wrap::Square);
        let gap = place.distance.map(|d| d.0.emu().clamp(0, 20_116_800));
        let side = gap.unwrap_or(114_300).to_string();
        let above = gap.unwrap_or(0).to_string();
        x.open(
            outer,
            &[
                ("distT", &above),
                ("distB", &above),
                ("distL", &side),
                ("distR", &side),
                ("simplePos", "0"),
                (
                    "relativeHeight",
                    // Below the watermark, which Word counts from
                    // 251657728 here, or above all of it.
                    &(if wrap == Wrap::Behind {
                        1024
                    } else {
                        251_658_240u64
                    } + id.parse::<u64>().unwrap_or(0))
                    .to_string(),
                ),
                ("behindDoc", if wrap == Wrap::Behind { "1" } else { "0" }),
                ("locked", "0"),
                ("layoutInCell", "1"),
                ("allowOverlap", "1"),
            ],
        );
        x.empty("wp:simplePos", &[("x", "0"), ("y", "0")]);
        let x_from = match place.x_from.unwrap_or(XFrom::Column) {
            XFrom::Column => "column",
            XFrom::Margin => "margin",
            XFrom::Page => "page",
        };
        // A place by a word needs something of a fixed height to be
        // measured from: the margins, not the paragraph.
        let y_by_word = matches!(place.y, Some(Place::Start | Place::Middle | Place::End));
        let y_from = match place.y_from {
            Some(YFrom::Margin) => "margin",
            Some(YFrom::Page) => "page",
            Some(YFrom::Paragraph | YFrom::Line) | None if y_by_word => "margin",
            Some(YFrom::Line) => "line",
            Some(YFrom::Paragraph) | None => "paragraph",
        };
        for (tag, from, at, words) in [
            ("wp:positionH", x_from, place.x, ["left", "center", "right"]),
            ("wp:positionV", y_from, place.y, ["top", "center", "bottom"]),
        ] {
            x.open(tag, &[("relativeFrom", from)]);
            match at.unwrap_or(Place::Offset(Length::ZERO)) {
                Place::Offset(l) => {
                    let at = l.emu().clamp(-20_116_800, 20_116_800).to_string();
                    x.leaf("wp:posOffset", &[], &at);
                }
                Place::Start => {
                    x.leaf("wp:align", &[], words[0]);
                }
                Place::Middle => {
                    x.leaf("wp:align", &[], words[1]);
                }
                Place::End => {
                    x.leaf("wp:align", &[], words[2]);
                }
            }
            x.close(tag);
        }
        let text = match place.wrap_side.unwrap_or(WrapSide::Both) {
            WrapSide::Both => "bothSides",
            WrapSide::Left => "left",
            WrapSide::Right => "right",
            WrapSide::Largest => "largest",
        };
        x.empty(
            "wp:extent",
            &[("cx", &f.size.0.to_string()), ("cy", &f.size.1.to_string())],
        );
        x.empty(
            "wp:effectExtent",
            &[
                ("l", f.room.0),
                ("t", f.room.1),
                ("r", f.room.0),
                ("b", f.room.1),
            ],
        );
        match wrap {
            Wrap::Square | Wrap::Inline => {
                x.empty("wp:wrapSquare", &[("wrapText", text)]);
            }
            Wrap::Tight => {
                // The outline: its box, if nothing else is known.
                x.open("wp:wrapTight", &[("wrapText", text)]);
                x.open("wp:wrapPolygon", &[("edited", "0")]);
                let around = f
                    .hull
                    .unwrap_or(&[(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)]);
                for (i, (px, py)) in around.iter().chain(around.first()).enumerate() {
                    let at = |v: f64| ((v * 21_600.0).round() as i64).to_string();
                    let name = if i == 0 { "wp:start" } else { "wp:lineTo" };
                    x.empty(name, &[("x", &at(*px)), ("y", &at(*py))]);
                }
                x.close("wp:wrapPolygon").close("wp:wrapTight");
            }
            Wrap::TopBottom => {
                x.empty("wp:wrapTopAndBottom", &[]);
            }
            Wrap::Behind | Wrap::Front => {
                x.empty("wp:wrapNone", &[]);
            }
        }
    } else {
        x.open(
            outer,
            &[
                ("distT", "0"),
                ("distB", "0"),
                ("distL", "0"),
                ("distR", "0"),
            ],
        );
        x.empty(
            "wp:extent",
            &[("cx", &f.size.0.to_string()), ("cy", &f.size.1.to_string())],
        );
        x.empty(
            "wp:effectExtent",
            &[
                ("l", f.room.0),
                ("t", f.room.1),
                ("r", f.room.0),
                ("b", f.room.1),
            ],
        );
    }
    said(x, "wp:docPr", &f.said());
    if f.keeps_shape {
        x.open("wp:cNvGraphicFramePr", &[]);
        x.empty(
            "a:graphicFrameLocks",
            &[("xmlns:a", A), ("noChangeAspect", "1")],
        );
        x.close("wp:cNvGraphicFramePr");
    } else {
        x.empty("wp:cNvGraphicFramePr", &[]);
    }
    outer
}

/// The pictures and other parts of the template that the file uses, by
/// their places in its lists.
#[derive(Debug, Default)]
pub struct OfTemplate {
    /// Pictures.
    pub media: std::collections::BTreeSet<usize>,
    /// Charts, diagrams and what belongs to them.
    pub parts: std::collections::BTreeSet<usize>,
}

/// The relationships of a part of a template, for the file: its pictures
/// under names of their own below `folder`, and its web addresses.
pub fn template_links(
    links: &[crate::template::Link],
    template: &crate::template::Template,
    up: &str,
    used: &mut OfTemplate,
) -> Vec<(String, String, String, bool)> {
    links
        .iter()
        .filter_map(|link| match &link.target {
            crate::template::Target::Media(place) => {
                let extension = template.media.get(*place)?.extension;
                used.media.insert(*place);
                Some((
                    link.id.clone(),
                    rel::IMAGE.to_owned(),
                    format!("{up}media/template{}.{extension}", place + 1),
                    false,
                ))
            }
            crate::template::Target::Address(address) => Some((
                link.id.clone(),
                rel::HYPERLINK.to_owned(),
                address.clone(),
                true,
            )),
            crate::template::Target::Part(place) => {
                let name = &template.parts.get(*place)?.name;
                used.parts.insert(*place);
                Some((
                    link.id.clone(),
                    link.kind.clone(),
                    format!("{up}{name}"),
                    false,
                ))
            }
        })
        .collect()
}

/// How high the letters of a font are, in shares of its size: above and
/// below the line they stand on as Word counts a line, and capitals.
#[derive(Debug, Clone, Copy)]
struct Letters {
    up: f64,
    down: f64,
    cap: f64,
}

impl Letters {
    /// Those of a font, or usual ones if the font is not known.
    fn of(font: &str) -> Self {
        let (up, down, cap) = match font.to_ascii_lowercase().as_str() {
            "calibri" | "carlito" => (0.952, 0.269, 0.644),
            "arial" | "helvetica" | "liberation sans" => (0.905, 0.245, 0.716),
            "times new roman" | "times" | "liberation serif" => (0.891, 0.258, 0.662),
            "cambria" => (0.950, 0.222, 0.667),
            "georgia" => (0.917, 0.219, 0.692),
            "verdana" => (1.005, 0.210, 0.727),
            "tahoma" => (1.000, 0.207, 0.727),
            "segoe ui" => (1.079, 0.251, 0.700),
            "garamond" => (0.862, 0.263, 0.650),
            _ => (0.940, 0.250, 0.680),
        };
        Self { up, down, cap }
    }
}

/// The page setup of a cover: the paper of the document, and of what else
/// stands on a page only its own.
fn cover_page(doc: &PageSetup, own: &PageSetup) -> PageSetup {
    let empty = || Some(crate::model::Content(Vec::new()));
    let mut page = doc.merged(own);
    page.header = own.header.clone().or_else(empty);
    // A number that is asked for brings its own footer.
    let footer = || own.numbering.is_none().then(empty).flatten();
    page.footer = own.footer.clone().or_else(footer);
    page.even_header = own.even_header.clone().or_else(empty);
    page.even_footer = own.even_footer.clone().or_else(footer);
    page.columns.clone_from(&own.columns);
    page.valign = own.valign;
    page.numbering.clone_from(&own.numbering);
    page.line_numbers = own.line_numbers.clone();
    page.stroke = own.stroke.clone();
    page.watermark = own.watermark.clone();
    page.background = own.background.clone();
    page.foreground = own.foreground.clone();
    page
}

/// A sheet in the colour of a section, behind everything on its pages.
fn paper(fill: crate::shape::Fill, setup: &PageSetup) -> Block {
    use crate::shape::{Form, Shape, ShapeSpec};
    let (w, h) = setup.size();
    let side = |v: i32| Some(Width::Fixed(Length::pt(f64::from(v) / 20.0)));
    let place = crate::model::behind_the_page();
    let par = place.paragraph(None, None, None);
    let sheet = Shape {
        tag: "rect",
        spec: ShapeSpec {
            width: side(w),
            height: side(h),
            fill: Some(fill),
            stroke: Stroke::None,
            decorative: true,
            place,
            ..ShapeSpec::default()
        },
        form: Form::Preset("rect"),
        glue: None,
        tilt: None,
        mirror: false,
        flow: crate::shape::TextFlow::default(),
        mark: None,
        in_line: None,
    };
    Block::Par(Par {
        text: Inline(vec![Inl::Shape(Box::new(sheet))]),
        par,
        ..Par::default()
    })
}

fn section_room(setup: &PageSetup) -> SectionRoom {
    let m = setup.margins();
    let paper = setup.size();
    SectionRoom {
        column: setup.column_width(),
        text: setup.text_width(),
        height: (paper.1 - m.top - m.bottom).max(720),
        paper,
        numbered: numbers_lines(setup),
    }
}

/// Whether the lines of a section are numbered.
fn numbers_lines(setup: &PageSetup) -> bool {
    matches!(
        &setup.line_numbers,
        Some(crate::model::LineNumbersSpec(Some(_)))
    )
}

/// The levels of a list style.
fn styled_list(style: &crate::model::Style, id: &str) -> Abstract {
    let mut def = Abstract {
        style: Some(id.to_owned()),
        ..Abstract::default()
    };
    let mut base = 0;
    for (depth, place) in def.levels.iter_mut().enumerate() {
        let Some(l) = style.levels.get(depth).or(style.levels.last()) else {
            break;
        };
        let pattern = l.numbering.as_deref().and_then(|n| Pattern::parse(n).ok());
        // Numbers with the levels above them need more room.
        let room = if l.full {
            360 + 180 * depth as i32
        } else {
            360
        };
        let marker = match pattern {
            Some(p) => Marker::Number(p, l.full, l.start),
            None => Marker::Bullet(l.marker.clone().unwrap_or_default()),
        };
        let level = Level {
            marker,
            at: base + l.indent.map_or(360, |s| s.0.twips()),
            body: l.body_indent.map_or(room, |s| s.0.twips()).max(60),
            style: None,
            space_after: false,
            to_the_left: false,
            look: l.props.clone(),
            raw: None,
        };
        base = level.text_at() - 360;
        *place = Some(level);
    }
    def
}

/// Whether a paragraph is nothing but the anchor of a floating picture.
fn is_anchor(p: &Par) -> bool {
    matches!(p.text.0.as_slice(), [Inl::Image(picture)] if picture.image.place.floats())
        || matches!(p.text.0.as_slice(), [Inl::Chart(chart)] if chart.place.floats())
        || matches!(p.text.0.as_slice(), [Inl::Diagram(d)] if d.spec.place.floats())
        || matches!(p.text.0.as_slice(), [Inl::Shape(shape)] if shape.spec.place.floats())
        || matches!(p.text.0.as_slice(), [Inl::Group(group)] if group.spec.place.floats())
}

/// What fills the lines of a text, if every line has at most one place that
/// is filled, all in the same way, and no other tab.
fn only_leader(text: &[Inl]) -> Option<Leader> {
    fn walk(text: &[Inl], free: &mut bool, found: &mut Option<Leader>) -> bool {
        text.iter().all(|inl| match inl {
            // A tab or a new line can be written into a text as well.
            Inl::Text(t) => !t.contains(['\t', '\n', '\r']),
            Inl::PageNumber(_) | Inl::PageCount(_) => true,
            Inl::Linebreak => {
                *free = true;
                true
            }
            Inl::Repeat(leader, _) => {
                std::mem::take(free) && *found.get_or_insert(*leader) == *leader
            }
            Inl::Span(span) => walk(&span.text.0, free, found),
            Inl::Shape(s) => s.in_line.is_some(),
            // Anything else can hold a tab or be as wide as the line.
            _ => false,
        })
    }
    let mut found = None;
    walk(text, &mut true, &mut found).then_some(found).flatten()
}

/// What fills a line in several places, each with the width of the text
/// after it; and first the width of the text before all of them. In points,
/// for letters of this size.
fn several_leaders(text: &[Inl], size: f64, avail: f64) -> Option<(f64, Vec<(Leader, f64)>)> {
    type Found = (f64, Vec<(Leader, f64)>);
    fn walk(text: &[Inl], size: f64, avail: f64, found: &mut Found) -> bool {
        text.iter().all(|inl| {
            let wide = match inl {
                Inl::Text(t) if !t.contains(['\t', '\n', '\r']) => {
                    if t.is_empty() {
                        0.0
                    } else {
                        crate::shape::rough_width(t) * size
                    }
                }
                Inl::PageNumber(_) | Inl::PageCount(_) => size,
                Inl::Repeat(leader, _) => {
                    found.1.push((*leader, 0.0));
                    return true;
                }
                Inl::Span(span) => {
                    let size = span.props.size.map_or(size, |s| s.0.0);
                    return walk(&span.text.0, size, avail, found);
                }
                Inl::Shape(s) if s.in_line.is_some() => {
                    let room = crate::shape::Room {
                        width: avail,
                        height: 0.0,
                    };
                    s.size_in_line(room, size).0
                }
                _ => return false,
            };
            match found.1.last_mut() {
                Some((_, after)) => *after += wide,
                None => found.0 += wide,
            }
            true
        })
    }
    let mut found = (0.0, Vec::new());
    (walk(text, size, avail, &mut found) && found.1.len() > 1).then_some(found)
}

/// Stands for the number of a watermark shape until the header it is in
/// is known to be a new one.
/// It holds a character that text never has once it is written, so it
/// cannot be met in what the document says.
const WATERMARK_ID: &str = "\u{0}watermark\u{0}";

/// Writes a text watermark as the run of a header paragraph: a shape of
/// the older drawing language, as Word writes it itself.
fn watermark_text(
    x: &mut Xml,
    mark: &crate::model::WatermarkText,
    setup: &PageSetup,
    doc: &Document,
) {
    // The outline that carries text along a straight line.
    const SHAPE_TYPE: &str = concat!(
        r##"<v:shapetype id="_x0000_t136" coordsize="21600,21600" o:spt="136" adj="10800" path="m@7,l@8,m@5,21600l@6,21600e">"##,
        r##"<v:formulas><v:f eqn="sum #0 0 10800"/><v:f eqn="prod #0 2 1"/><v:f eqn="sum 21600 0 @1"/><v:f eqn="sum 0 0 @2"/>"##,
        r##"<v:f eqn="sum 21600 0 @3"/><v:f eqn="if @0 @3 0"/><v:f eqn="if @0 21600 @1"/><v:f eqn="if @0 0 @2"/><v:f eqn="if @0 @4 21600"/>"##,
        r##"<v:f eqn="mid @5 @6"/><v:f eqn="mid @8 @5"/><v:f eqn="mid @7 @8"/><v:f eqn="mid @6 @7"/><v:f eqn="sum @6 0 @5"/></v:formulas>"##,
        r##"<v:path textpathok="t" o:connecttype="custom" o:connectlocs="@9,0;@10,10800;@11,21600;@12,10800" o:connectangles="270,180,90,0"/>"##,
        r##"<v:textpath on="t" fitshape="t"/><v:handles><v:h position="#0,bottomRight" xrange="6629,14971"/></v:handles>"##,
        r##"<o:lock v:ext="edit" text="t" shapetype="t"/></v:shapetype>"##,
    );
    let (page_w, page_h) = setup.size();
    let m = setup.margins();
    let gutter = setup.gutter.map_or(0, |g| g.0.twips());
    let room_w = f64::from((page_w - m.left - m.right - gutter).max(720)) / 20.0;
    let room_h = f64::from((page_h - m.top - m.bottom).max(720)) / 20.0;
    // Sixty-thousandths of a degree, rounded first: next to a full turn
    // is no turn.
    let turn = ((mark.rotate.unwrap_or(-45.0) * 60_000.0).round() as i64).rem_euclid(21_600_000)
        as f64
        / 60_000.0;
    let (sin, cos) = turn.to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    // The shape is as high as the ink of the letters: capital letters
    // fill less of the height than letters that reach below the line.
    let below = mark.text.chars().any(|c| "gjpqyQ,;".contains(c));
    let ink = if below { 0.93 } else { 0.72 };
    let wide = crate::shape::rough_width(&mark.text);
    let size = match mark.size {
        Some(size) => size.0.0,
        // As large as fits between the margins once it is turned.
        None => (room_w / (wide * cos + ink * sin)).min(room_h / (wide * sin + ink * cos)),
    };
    // Word takes shapes up to 22 inches. A longer text is made smaller
    // as a whole, so that its letters keep their shape.
    let size = size.min(1584.0 / wide.max(ink));
    let (w, h) = ((wide * size).max(1.0), (ink * size).max(1.0));
    let color = mark
        .color
        .filter(|c| *c != crate::values::Color::Auto)
        .map_or_else(|| "C0C0C0".to_owned(), |c| c.hex_string(&doc.theme));
    let shows = mark.opacity.unwrap_or(0.5).clamp(0.0, 1.0);
    let font = mark
        .font
        .as_ref()
        .or(doc.props.font.as_ref())
        .or(doc.theme.body_font.as_ref())
        .map_or("Calibri", |f| f.0.as_str());
    // A font name stands between quotes inside a style.
    let font: String = font.chars().filter(|c| !"\"';\\".contains(*c)).collect();
    let mut style = format!(
        "position:absolute;margin-left:0;margin-top:0;width:{w:.2}pt;height:{h:.2}pt;rotation:{turn};z-index:-251658752;mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin"
    );
    if turn == 0.0 {
        style = style.replace("rotation:0;", "");
    }
    // Word stretches the letters to the shape, whatever size is named
    // here. But it first sets the text at the named size into the width of
    // the shape and breaks the line where it does not fit; at 1 pt, which
    // Word itself writes, Word for the Mac breaks as if 36 pt had been
    // named. A third of the true height leaves room for an estimate of
    // the width that is far off. Sizes under about 8 pt count as 8 pt, so
    // a text of much more than a hundred letters is still broken in two.
    let named = (h / 3.0).floor().clamp(2.0, 36.0);
    let mut letters = format!("font-family:\"{font}\";font-size:{named}pt");
    if mark.bold {
        letters.push_str(";font-weight:bold");
    }
    if mark.italic {
        letters.push_str(";font-style:italic");
    }
    x.open("w:r", &[]);
    x.open("w:rPr", &[]).empty("w:noProof", &[]).close("w:rPr");
    x.open("w:pict", &[]);
    x.raw(SHAPE_TYPE);
    // The number of the shape is set once the header is known to be a
    // new one; until then a mark stands for it that no text can hold.
    x.raw(&format!(
        "<v:shape id=\"PowerPlusWaterMarkObject{WATERMARK_ID}\" o:spid=\"_x0000_s{WATERMARK_ID}\" type=\"#_x0000_t136\" style=\"{}\" o:allowincell=\"f\" fillcolor=\"#{}\" stroked=\"f\">",
        crate::xml::escape(&style),
        crate::xml::escape(&color),
    ));
    x.empty("v:fill", &[("opacity", &format!("{:.3}", shows.abs()))]);
    x.empty("v:textpath", &[("style", &letters), ("string", &mark.text)]);
    x.raw("</v:shape>").close("w:pict").close("w:r");
}

/// The code of a field, what it shows at first, and whether Word has to
/// work it out when it opens the document.
fn field_code(f: &crate::model::Field, doc: &Document) -> (String, String, bool) {
    use crate::model::FieldName as N;
    let info = &doc.info;
    let picture = |code: &str| match &f.format {
        // The format was checked: no quotes and no backslashes.
        Some(format) => format!("{code} \\@ \"{format}\""),
        None => code.to_owned(),
    };
    let text = |s: &Option<String>| s.clone().unwrap_or_default();
    match f.name.unwrap_or(N::Date) {
        // Word works dates out again whenever it opens the document.
        N::Date => (picture("DATE"), String::new(), false),
        N::Time => (picture("TIME"), String::new(), false),
        N::Created => (picture("CREATEDATE"), String::new(), true),
        N::Saved => (picture("SAVEDATE"), String::new(), true),
        N::Printed => (picture("PRINTDATE"), String::new(), true),
        N::Author => ("AUTHOR".into(), info.author.0.join("; "), false),
        N::Title => ("TITLE".into(), text(&info.title), false),
        N::Subject => ("SUBJECT".into(), text(&info.subject), false),
        N::Keywords => ("KEYWORDS".into(), info.keywords.0.join(", "), false),
        N::Company => ("DOCPROPERTY Company".into(), text(&info.company), false),
        N::FileName => ("FILENAME".into(), String::new(), true),
        N::SectionPages => ("SECTIONPAGES".into(), "1".into(), false),
        N::Section => ("SECTION".into(), "1".into(), false),
        N::Property => {
            // The name was checked: no quotes and no backslashes.
            let name = f.property.as_deref().unwrap_or_default();
            let lower = name.to_lowercase();
            let found = info.custom.iter().find(|(k, _)| k.to_lowercase() == lower);
            let (name, shown) = found.map_or((name, String::new()), |(k, v)| (k, v.shown()));
            (format!("DOCPROPERTY \"{name}\""), shown, false)
        }
        N::Merge => {
            // These were checked too.
            let column = f.column.as_deref().unwrap_or_default();
            let mut code = format!("MERGEFIELD \"{column}\"");
            for (switch, text) in [("\\b", &f.before), ("\\f", &f.after)] {
                if let Some(text) = text.as_ref().filter(|t| !t.is_empty()) {
                    code.push_str(&format!(" {switch} \"{text}\""));
                }
            }
            (code, format!("«{column}»"), false)
        }
        N::MergeRecord => ("MERGEREC".into(), "«1»".into(), false),
        N::NextRecord => ("NEXT".into(), String::new(), false),
        // Built-in heading styles can be named by their level, in any
        // language of Word.
    }
}

/// The direction of a paragraph, for callers outside this module.
pub fn is_rtl(text: &TextProps) -> bool {
    text.dir == Some(Dir::Rtl)
}
