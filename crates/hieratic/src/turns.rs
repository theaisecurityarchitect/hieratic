//! What changes the page in the middle of the content: a page break that
//! brings another page setup, and text set in columns. Word knows sections
//! for that, so the content is cut into sections here.

use serde_json::{Map, Value};

use crate::decode::{Cx, decode_map};
use crate::model::{
    Block, Content, Document, PageColumns, PageSetup, Section, SectionStart, holder,
};
use crate::object;
use crate::values::Size;

object! {
    /// A page break, perhaps with another page setup from there on.
    pub struct PageBreak {
        /// What is different on the pages from here on. The rest stays as it was; null takes a header or footer away.
        pub page: Option<PageSetup>,
        /// The number of the new page. Those after it count on.
        pub number: Option<u32>,
        /// Whether the text goes on at the next "odd" or "even" page.
        pub to: Option<SectionStart>,
        /// Whether no page stays empty for it. In Word this is always so.
        pub weak: Option<bool>,
    }
}

object! {
    /// Content set in columns on the page, between text over the whole width.
    pub struct Columns {
        /// What is set in columns.
        pub content: Content,
        /// How many columns there are, or the width of each, such as ["5cm", "1fr"].
        pub count: PageColumns = PageColumns::alike(2),
        /// The space between them.
        pub gutter: Option<Size>,
        /// Whether a line is drawn between them.
        pub rule: Option<bool>,
        /// Whether the columns end at the same height. In Word they always do where text follows.
        pub balance: Option<bool>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
    required(content)
}

/// A place in the content from which the page is another one.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// Where it stands in the JSON.
    place: String,
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Break {
        page: PageSetup,
        /// Which margins are named: left, top, right, bottom.
        margins: [bool; 4],
    },
    /// The columns, what is in them, and the space above and below.
    Columns(PageSetup, Content, [Option<Size>; 2]),
}

/// The sides of a margin an object names.
fn named(map: &Map<String, Value>) -> [bool; 4] {
    let margin = map.get("page").and_then(|p| p.get("margin"));
    let Some(Value::Object(sides)) = margin else {
        return [true; 4];
    };
    let has = |keys: [&str; 3]| keys.iter().any(|k| sides.contains_key(*k));
    [
        has(["left", "x", "rest"]),
        has(["top", "y", "rest"]),
        has(["right", "x", "rest"]),
        has(["bottom", "y", "rest"]),
    ]
}

/// Whether a turn may stand here. Says why not.
fn may_stand(what: &str, cx: &mut Cx) -> bool {
    if cx.hidden {
        return true;
    }
    if cx.in_change {
        cx.error_hint(
            format!("{what} cannot be put into an existing file"),
            "use a \"section\" with its own \"page\"",
        );
        return false;
    }
    if !matches!(
        holder(&cx.pointer(), cx),
        Some((_, false)) | Some((true, _))
    ) && !cx
        .pointer()
        .strip_prefix("/content/")
        .is_some_and(|n| !n.contains('/'))
    {
        cx.error_hint(
            format!("{what} stands in the content of the document or of a section"),
            "Word divides only the text of the pages; inside of other elements a \"grid\" sets content side by side",
        );
        return false;
    }
    true
}

/// Reads a page break.
pub(crate) fn page_break(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let mut b: PageBreak = decode_map(map, cx, &["type"]);
    if b.page.is_none() && b.number.is_none() && b.to.is_none() {
        return Some(Block::Pagebreak);
    }
    if !may_stand("a page break with another page", cx) {
        return None;
    }
    if !matches!(b.to, None | Some(SectionStart::Odd | SectionStart::Even)) {
        cx.key("to", |cx| {
            cx.error_hint(
                "a page break leads to an odd or an even page",
                "write \"odd\" or \"even\"",
            );
        });
        return None;
    }
    let mut page = b.page.take().unwrap_or_default();
    if page.start.is_some() || page.number_start.is_some() {
        cx.key("page", |cx| {
            cx.error_hint(
                "a page break says with \"to\" and \"number\" where and how it goes on",
                "remove \"start\" and \"number_start\" here",
            );
        });
    }
    // Nothing takes a header away.
    for (key, value) in map
        .get("page")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if value.is_null() {
            let nothing = Some(Content(Vec::new()));
            match key.replace('-', "_").as_str() {
                "header" => page.header = nothing,
                "footer" => page.footer = nothing,
                _ => {}
            }
        }
    }
    if let Some(Value::Object(sizes)) = map.get("page") {
        crate::room::page(sizes, cx, true);
    }
    page.start = Some(b.to.unwrap_or(SectionStart::Page));
    page.number_start = b.number;
    cx.key("page", |cx| page.check_partial(cx));
    Some(Block::Turn(Box::new(Turn {
        place: cx.pointer(),
        kind: Kind::Break {
            page,
            margins: named(map),
        },
    })))
}

/// Reads content in columns.
pub(crate) fn columns(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    if !may_stand("\"columns\"", cx) {
        return None;
    }
    let c: Columns = decode_map(map, cx, &["type"]);
    if c.balance == Some(false) {
        cx.key("balance", |cx| {
            cx.warn(
                "has no effect: Word makes columns equally high where text over the whole width follows",
                Some("a \"colbreak\" says where a column ends".into()),
            );
        });
    }
    let page = PageSetup {
        columns: Some(c.count),
        column_gutter: c.gutter,
        column_rule: c.rule,
        start: Some(SectionStart::Continuous),
        ..PageSetup::default()
    };
    if !(1..=45).contains(&page.column_count_given()) {
        cx.key("count", |cx| cx.error("a page has 1 to 45 columns", None));
    }
    Some(Block::Turn(Box::new(Turn {
        place: cx.pointer(),
        kind: Kind::Columns(page, c.content, [c.above, c.below]),
    })))
}

/// The sections being made.
struct Cut {
    out: Vec<Block>,
    places: Vec<String>,
    /// The page setup from the last break on, over that of the document.
    page: PageSetup,
    /// The section that is open, with its place.
    open: Option<(Section, String)>,
    /// Whether its page was asked for, also if it stays empty.
    asked: bool,
}

impl Cut {
    fn section(page: PageSetup) -> Section {
        Section {
            page,
            ..Section::default()
        }
    }

    fn put(&mut self, block: Block) {
        match &mut self.open {
            Some((s, _)) => s.content.0.push(block),
            None => self.out.push(block),
        }
    }

    /// Ends the section that is open. If nothing stands in it, the next one
    /// begins where it would have: its place and its number are given back.
    /// An empty page that was asked for stays, unless `follows` says that
    /// something comes on the same page.
    fn close(&mut self, follows: bool) -> Option<(Option<SectionStart>, Option<u32>)> {
        let (s, place) = self.open.take()?;
        if s.content.0.is_empty() {
            let begins = (s.page.start, s.page.number_start);
            if follows {
                return Some(begins);
            }
            if !self.asked {
                return None;
            }
        }
        self.out.push(Block::Section(Box::new(s)));
        self.places.push(place);
        None
    }

    fn open(&mut self, start: Option<SectionStart>, number: Option<u32>, place: &str) {
        let mut page = self.page.clone();
        page.start = start;
        page.number_start = number;
        self.open = Some((Self::section(page), place.to_owned()));
    }

    fn turn(&mut self, turn: Turn, around: &PageSetup) {
        let Turn { place, kind } = turn;
        match kind {
            Kind::Break { mut page, margins } => {
                self.close(false);
                // Margins that are not named stay.
                if let Some(margin) = &mut page.margin {
                    let before = self.page.margin.or(around.margin);
                    let before = before.unwrap_or_else(PageSetup::usual_margin);
                    let sides = [
                        (&mut margin.left, before.left),
                        (&mut margin.top, before.top),
                        (&mut margin.right, before.right),
                        (&mut margin.bottom, before.bottom),
                    ];
                    for ((side, before), named) in sides.into_iter().zip(margins) {
                        if !named {
                            *side = before;
                        }
                    }
                }
                let (start, number) = (page.start, page.number_start);
                self.page = self.page.merged(&page);
                self.open(start, number, &place);
                self.asked = true;
            }
            Kind::Columns(page, content, [above, below]) => {
                let space = |amount: Size| {
                    Block::Space(crate::model::Space {
                        amount,
                        weak: false,
                    })
                };
                if let Some(above) = above.filter(|s| s.0.0 > 0.0) {
                    if self.open.is_none() && self.out.is_empty() {
                        self.open(None, None, &place);
                    }
                    self.put(space(above));
                }
                let begins = self.close(true);
                // The same numbers and headers go on.
                let mut s = Self::section(self.page.merged(&page));
                (s.page.start, s.page.number_start) = begins.unwrap_or((page.start, None));
                s.content = content;
                self.out.push(Block::Section(Box::new(s)));
                self.places.push(place.clone());
                self.open(Some(SectionStart::Continuous), None, &place);
                if let Some(below) = below.filter(|s| s.0.0 > 0.0) {
                    self.put(space(below));
                }
                self.asked = false;
            }
        }
    }
}

fn has_turns(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| match b {
        Block::Turn(_) => true,
        Block::Section(s) => has_turns(&s.content.0),
        _ => false,
    })
}

fn sections_in(blocks: &[Block]) -> usize {
    let of = |b: &Block| match b {
        Block::Section(_) => 1,
        Block::Control(c) if c.items.is_none() => sections_in(&c.content.0),
        _ => 0,
    };
    blocks.iter().map(of).sum()
}

impl Document {
    /// Cuts the content into sections where the page changes.
    pub(crate) fn settle_turns(&mut self, cx: &mut Cx) {
        if !has_turns(&self.content.0) {
            return;
        }
        let mut given = std::mem::take(&mut cx.section_places).into_iter();
        let mut cut = Cut {
            out: Vec::new(),
            places: Vec::new(),
            page: PageSetup::default(),
            open: None,
            asked: false,
        };
        for block in std::mem::take(&mut self.content.0) {
            match block {
                Block::Turn(t) => cut.turn(*t, &self.page),
                Block::Section(mut s) => {
                    let place = given.next().unwrap_or_default();
                    let again = cut.open.is_some().then(|| cut.page.clone());
                    cut.close(false);
                    if has_turns(&s.content.0) {
                        let cover = s.cover;
                        let around = self.page.merged(&s.page);
                        let blocks = std::mem::take(&mut s.content.0);
                        let before = std::mem::replace(&mut cut.page, s.page.clone());
                        cut.open = Some((*s, place.clone()));
                        cut.asked = false;
                        for block in blocks {
                            match block {
                                Block::Turn(t) if !cover => cut.turn(*t, &around),
                                Block::Turn(t) => cx.error_at(
                                    t.place,
                                    "the cover is one page with one setup",
                                    Some("put this after the cover".into()),
                                ),
                                block => cut.put(block),
                            }
                        }
                        cut.close(false);
                        cut.page = before;
                    } else {
                        cut.out.push(Block::Section(s));
                        cut.places.push(place.clone());
                    }
                    // What a break said before goes on after the section.
                    if again.is_some() {
                        cut.open(None, None, &place);
                        cut.asked = false;
                    }
                }
                block => {
                    let held = sections_in(std::slice::from_ref(&block));
                    if held > 0 {
                        cut.close(false);
                        cut.places.extend(given.by_ref().take(held));
                        cut.out.push(block);
                    } else {
                        cut.put(block);
                    }
                }
            }
        }
        cut.close(false);
        if cut.places.len() > crate::model::MAX_SECTIONS {
            cx.error(
                format!(
                    "a document has at most {} sections, and each change of the page is one",
                    crate::model::MAX_SECTIONS
                ),
                None,
            );
        }
        self.content.0 = cut.out;
        cx.section_places = cut.places;
    }
}
