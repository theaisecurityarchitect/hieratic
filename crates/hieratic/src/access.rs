//! What keeps people from reading a Word file with a screen reader or with
//! weak eyes: pictures without a description, texts without headings, tables
//! without a header, links that do not say where they lead, pale letters.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde_json::{Value, json};

use crate::edit::text_of;
use crate::places::{Story, blocks_of, cut, story_kind, story_names, val, wrapper};
use crate::xml::Element;

/// The most findings that are listed.
const MOST: usize = 500;
/// How many paragraphs a text has, apart from its tables, before it needs headings.
const LONG: usize = 25;
/// How deep styles may build on each other.
const CHAIN: usize = 20;
/// The contrast small and large letters need, as WCAG 2.2 AA says.
const SMALL: f64 = 4.5;
const LARGE: f64 = 3.0;

/// What a style says that matters here.
#[derive(Debug, Default, Clone)]
struct Look {
    level: Option<usize>,
    color: Option<String>,
    fill: Option<String>,
    /// In half points.
    size: Option<f64>,
    bold: Option<bool>,
    hidden: Option<bool>,
    /// Whether a table style colours anything.
    colours: bool,
    /// Whether a table style draws lines or backgrounds, if it says so.
    lines: Option<bool>,
}

struct Style {
    based: Option<String>,
    look: Look,
}

struct Checker<'a> {
    styles: BTreeMap<String, Style>,
    plain: Look,
    /// The style of the paragraphs that name none.
    usual: Option<String>,
    /// The same for tables.
    usual_table: Option<String>,
    /// Whether the page is white where nothing says otherwise: no colour
    /// for all pages, and nothing that lies behind the text.
    white: bool,
    place: &'a str,
    block: Option<usize>,
    out: Vec<Value>,
    said: BTreeSet<String>,
    headings: usize,
    last: usize,
    paragraphs: usize,
    deadline: Option<Instant>,
    steps: usize,
    late: bool,
}

/// What stands around a paragraph.
#[derive(Clone, Default)]
struct Around {
    fill: Option<String>,
    /// Whether what is behind the letters is not known.
    unknown: bool,
    /// Whether it is one of the blocks of the text.
    block: bool,
    /// Whether it stands in a text box.
    boxed: bool,
}

fn on(e: Option<&Element>) -> Option<bool> {
    e.map(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")))
}

fn fill_of(props: &Element) -> Option<String> {
    let shd = props.child("w:shd")?;
    // A pattern mixes two colours.
    if !matches!(shd.attr("w:val"), None | Some("clear" | "nil")) {
        return Some("?".into());
    }
    shd.attr("w:fill").map(colour)
}

/// A colour as it stands there, or a mark if it is none.
fn colour(text: &str) -> String {
    if text == "auto" || text.len() == 6 {
        text
    } else {
        "?"
    }
    .to_owned()
}

fn letters(props: Option<&Element>, look: &mut Look) {
    let Some(props) = props else { return };
    if let Some(color) = val(props, "w:color") {
        look.color = Some(colour(color));
    }
    if let Some(size) = val(props, "w:sz").and_then(|s| s.trim().parse().ok()) {
        look.size = Some(size);
    }
    if let Some(bold) = on(props.child("w:b")) {
        look.bold = Some(bold);
    }
    if let Some(hidden) = on(props.child("w:vanish")) {
        look.hidden = Some(hidden);
    }
    // Word's own marker has colours of its own, so it counts as unknown.
    if props.child("w:highlight").is_some() {
        look.fill = Some("?".into());
    } else if let Some(fill) = fill_of(props) {
        look.fill = Some(fill);
    }
}

fn level_of(props: Option<&Element>) -> Option<usize> {
    let level: usize = val(props?, "w:outlineLvl")?.trim().parse().ok()?;
    Some(if level < 9 { level + 1 } else { 0 })
}

impl Look {
    fn lay_over(&mut self, over: &Look) {
        self.level = over.level.or(self.level);
        self.color = over.color.clone().or(self.color.take());
        self.fill = over.fill.clone().or(self.fill.take());
        self.size = over.size.or(self.size);
        self.bold = over.bold.or(self.bold);
        self.hidden = over.hidden.or(self.hidden);
        self.lines = over.lines.or(self.lines);
        self.colours |= over.colours;
    }
}

/// The part of the light a colour gives back, from 0 to 1.
fn light(color: &str) -> Option<f64> {
    if color.len() != 6 {
        return None;
    }
    let part = |i: usize| {
        let v = f64::from(u8::from_str_radix(color.get(i..i + 2)?, 16).ok()?) / 255.0;
        Some(if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        })
    };
    Some(0.2126 * part(0)? + 0.7152 * part(2)? + 0.0722 * part(4)?)
}

pub(crate) fn contrast(a: &str, b: &str) -> Option<f64> {
    let (a, b) = (light(a)?, light(b)?);
    Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

/// The text somebody sees, without what is deleted.
fn shown(e: &Element) -> String {
    let mut out = String::new();
    let mut stack = vec![e];
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:t" | "m:t" => out.push_str(&e.text()),
            "w:tab" | "w:ptab" | "w:br" => out.push(' '),
            "w:del" | "w:moveFrom" | "w:txbxContent" | "mc:Fallback" | "w:pPr" | "w:rPr" => {}
            _ => {
                let inner: Vec<&Element> = e.elements().collect();
                stack.extend(inner.into_iter().rev());
            }
        }
        if out.len() > 2000 {
            break;
        }
    }
    out
}

/// Whether something is deleted here, or moved to another place, and only
/// its trace is left.
fn gone(e: &Element) -> bool {
    ["w:del", "w:moveFrom"]
        .iter()
        .any(|name| !e.descendants(name).is_empty())
}

/// Whether one of these lines is drawn.
fn drawn(borders: &Element) -> bool {
    borders
        .elements()
        .any(|l| !matches!(l.attr("w:val"), Some("none" | "nil")))
}

/// Whether a table style draws lines or backgrounds, for all of a table or
/// for parts of it.
fn style_lines(style: &Element) -> Option<bool> {
    let says = |name: &str| style.descendants(name);
    let any = ["w:tblBorders", "w:tcBorders"]
        .iter()
        .flat_map(|name| says(name))
        .any(drawn)
        || says("w:shd")
            .iter()
            .any(|s| s.attr("w:fill").is_some_and(|f| f != "auto"));
    if any {
        return Some(true);
    }
    (!says("w:tblBorders").is_empty()).then_some(false)
}

/// The text of a link that is written as a field.
#[derive(Default)]
struct FieldLink {
    code: String,
    text: String,
    shows: bool,
    draws: bool,
    gone: bool,
}

/// The links of a paragraph that are fields between marks, as older files
/// have them.
fn field_links(p: &Element) -> Vec<FieldLink> {
    let mut out = Vec::new();
    let mut open: Vec<FieldLink> = Vec::new();
    let mut stack = vec![p];
    while let Some(e) = stack.pop() {
        match (e.name.as_str(), e.attr("w:fldCharType")) {
            ("w:fldChar", Some("begin")) => {
                // What is nested deeper than this is no text to read.
                if open.len() >= CHAIN {
                    return out;
                }
                open.push(FieldLink::default());
            }
            ("w:fldChar", Some("separate")) => {
                if let Some(field) = open.last_mut() {
                    field.shows = true;
                }
            }
            ("w:fldChar", Some("end")) => out.extend(open.pop().filter(|f| is_link(&f.code))),
            ("w:instrText", _) => {
                if let Some(field) = open.last_mut().filter(|f| !f.shows && f.code.len() < 100) {
                    field.code.push_str(&e.text());
                }
            }
            ("w:t" | "m:t", _) => {
                let shown = open.iter_mut().filter(|f| f.shows && f.text.len() < 2000);
                let text = e.text();
                shown.for_each(|f| f.text.push_str(&text));
            }
            ("w:drawing" | "w:pict", _) => open.iter_mut().for_each(|f| f.draws = true),
            ("w:del" | "w:moveFrom", _) => open.iter_mut().for_each(|f| f.gone = true),
            ("mc:Fallback" | "w:pPr" | "w:rPr", _) => {}
            _ => {
                let inner: Vec<&Element> = e.elements().collect();
                stack.extend(inner.into_iter().rev());
            }
        }
    }
    out
}

fn is_link(code: &str) -> bool {
    code.split_whitespace()
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("HYPERLINK"))
}

/// Whether a picture stands here.
fn draws(e: &Element) -> bool {
    ["w:drawing", "w:pict"]
        .iter()
        .any(|name| !e.descendants(name).is_empty())
}

fn cells(row: &Element) -> Vec<&Element> {
    let mut out = Vec::new();
    let mut stack = vec![row];
    while let Some(e) = stack.pop() {
        if e.name == "w:tc" {
            out.push(e);
            continue;
        }
        let inner: Vec<&Element> = e
            .elements()
            .filter(|c| c.name == "w:tc" || wrapper(&c.name))
            .collect();
        stack.extend(inner.into_iter().rev());
    }
    out
}

impl Checker<'_> {
    fn say(&mut self, kind: &str, message: String, hint: &str) {
        if self.out.len() >= MOST {
            return;
        }
        let mut entry = serde_json::Map::new();
        entry.insert("kind".into(), json!(kind));
        entry.insert("in".into(), json!(self.place));
        if let Some(block) = self.block {
            entry.insert("block".into(), json!(block));
        }
        entry.insert("message".into(), json!(message));
        entry.insert("hint".into(), json!(hint));
        self.out.push(Value::Object(entry));
    }

    fn style(&self, id: Option<&str>) -> Look {
        let mut chain = Vec::new();
        let mut next = id.map(str::to_owned);
        while let Some(style) = next.as_ref().and_then(|id| self.styles.get(id)) {
            chain.push(&style.look);
            if chain.len() >= CHAIN {
                break;
            }
            next.clone_from(&style.based);
        }
        let mut look = Look::default();
        for over in chain.into_iter().rev() {
            look.lay_over(over);
        }
        look
    }

    /// Looks at what stands side by side: blocks, or what is around them.
    fn blocks(&mut self, e: &Element, around: &Around, number: &mut usize) {
        for child in e.elements() {
            self.steps += 1;
            if self.steps.is_multiple_of(256) && self.deadline.is_some_and(|d| Instant::now() >= d)
            {
                self.late = true;
            }
            if self.late {
                return;
            }
            match child.name.as_str() {
                "w:p" | "w:tbl" => {
                    if around.block {
                        *number += 1;
                        self.block = Some(*number);
                    }
                    if child.name == "w:p" {
                        self.paragraph(child, around);
                    } else {
                        self.table(child, around);
                    }
                }
                name if wrapper(name) => self.blocks(child, around, number),
                "w:ins" | "w:moveTo" | "w:footnote" | "w:endnote" => {
                    self.blocks(child, around, number);
                }
                _ => {}
            }
        }
    }

    fn table(&mut self, table: &Element, around: &Around) {
        let mut rows = Vec::new();
        let mut stack = vec![table];
        while let Some(e) = stack.pop() {
            let inner: Vec<&Element> = e
                .elements()
                .filter(|c| c.name == "w:tr" || wrapper(&c.name))
                .collect();
            for c in inner.into_iter().rev() {
                stack.push(c);
            }
            // A row that was taken out is no longer part of it.
            let out = e.child("w:trPr").and_then(|p| p.child("w:del")).is_some();
            if e.name == "w:tr" && !out {
                rows.push(e);
            }
        }
        let props = table.child("w:tblPr");
        let wide = rows.first().map_or(0, |r| cells(r).len());
        let heads = rows.first().is_some_and(|r| {
            r.child("w:trPr")
                .is_some_and(|p| on(p.child("w:tblHeader")) == Some(true))
        });
        let named = props.and_then(|p| val(p, "w:tblStyle"));
        let style = self.style(named.or(self.usual_table.as_deref()));
        // Without any lines it only puts things side by side. A table that
        // says itself that it has none is one of these too, even if single
        // cells have a frame: cards, not data.
        let layout = match props.and_then(|p| p.child("w:tblBorders")) {
            Some(lines) => !drawn(lines),
            None => {
                let single = |row: &&Element| {
                    let own = row
                        .child("w:tblPrEx")
                        .and_then(|p| p.child("w:tblBorders"))
                        .is_some_and(drawn);
                    own || cells(row).iter().any(|c| {
                        c.child("w:tcPr")
                            .and_then(|p| p.child("w:tcBorders"))
                            .is_some_and(drawn)
                    })
                };
                style.lines != Some(true) && !rows.iter().any(single)
            }
        };
        if rows.len() > 1 && wide > 1 && !heads && !layout {
            self.say(
                "table",
                "a table does not say which row is its header".into(),
                "give it a \"header\", or in Word mark the first row as a header row that is repeated",
            );
        }
        for row in rows {
            for cell in cells(row) {
                let mut inner = Around {
                    block: false,
                    ..around.clone()
                };
                inner.unknown |= style.colours;
                if let Some(fill) = cell.child("w:tcPr").and_then(fill_of) {
                    inner.unknown = fill == "?";
                    inner.fill = (fill != "auto").then_some(fill);
                }
                self.blocks(cell, &inner, &mut 0);
                if self.late {
                    return;
                }
            }
        }
    }

    fn paragraph(&mut self, p: &Element, around: &Around) {
        let props = p.child("w:pPr");
        let mut look = self.plain.clone();
        let style = props.and_then(|p| val(p, "w:pStyle"));
        look.lay_over(&self.style(style.or(self.usual.as_deref())));
        look.level = level_of(props).or(look.level);
        if let Some(fill) = props.and_then(fill_of) {
            look.fill = Some(fill);
        }
        let text = shown(p);
        if around.block && !text.trim().is_empty() {
            self.paragraphs += 1;
        }
        if let Some(level) = look.level.filter(|l| *l > 0 && !around.boxed) {
            if text.trim().is_empty() && gone(p) {
                // Nothing is left of it once the change is accepted.
            } else if !text.trim().is_empty() || !draws(p) {
                self.heading(level, text.trim());
            } else if self.place == "document" {
                self.headings += 1;
                self.last = level;
            }
        }
        for link in field_links(p) {
            self.link(&link.text, link.draws || link.gone);
        }
        self.line(p, &look, around);
    }

    fn heading(&mut self, level: usize, text: &str) {
        if self.place != "document" {
            return;
        }
        if text.is_empty() {
            self.say(
                "heading",
                format!("a heading of level {level} is empty"),
                "give it a text, or take it out: readers stop at it and find nothing",
            );
            return;
        }
        if level > self.last + 1 {
            let before = match self.last {
                0 => "is the first one".to_owned(),
                last => format!("follows one of level {last}"),
            };
            self.say(
                "heading",
                format!(
                    "the heading \"{}\" of level {level} {before}",
                    cut(text.trim())
                ),
                "do not leave out levels: a reader takes it that a heading is missing",
            );
        }
        self.headings += 1;
        self.last = level;
    }

    fn line(&mut self, e: &Element, look: &Look, around: &Around) {
        for child in e.elements() {
            match child.name.as_str() {
                "w:r" => self.run(child, look, around),
                "w:hyperlink" => {
                    self.link(&shown(child), draws(child) || gone(child));
                    self.line(child, look, around);
                }
                "w:fldSimple" => {
                    if child.attr("w:instr").is_some_and(is_link) {
                        self.link(&shown(child), draws(child) || gone(child));
                    }
                    self.line(child, look, around);
                }
                "w:ins" | "w:moveTo" | "w:sdt" | "w:sdtContent" | "w:smartTag" | "w:customXml"
                | "w:dir" | "w:bdo" => self.line(child, look, around),
                _ => {}
            }
        }
    }

    /// Looks at the text of a link. `more` says that there is something else
    /// in it, or was.
    fn link(&mut self, text: &str, more: bool) {
        let text = text.trim();
        let bare = text
            .trim_end_matches(['.', '…', '»', '>', ' '])
            .to_lowercase();
        const EMPTY: [&str; 14] = [
            "here",
            "click here",
            "link",
            "more",
            "read more",
            "this link",
            "hier",
            "hier klicken",
            "klicken sie hier",
            "mehr",
            "weiterlesen",
            "ici",
            "aquí",
            "qui",
        ];
        if EMPTY.contains(&bare.as_str()) {
            self.say(
                "link",
                format!("a link is called \"{}\"", cut(text)),
                "let its text say where it leads: readers hear a list of links without the sentences around them",
            );
        } else if text.is_empty() && !more {
            self.say(
                "link",
                "a link has no text".into(),
                "give it a text that says where it leads, or take it out",
            );
        }
    }

    fn run(&mut self, run: &Element, look: &Look, around: &Around) {
        for child in run.elements() {
            match child.name.as_str() {
                "w:drawing" | "w:pict" | "mc:AlternateContent" => {
                    self.drawing(child, around);
                }
                _ => {}
            }
        }
        if around.unknown {
            return;
        }
        let text: String = run
            .elements()
            .filter(|c| c.name == "w:t")
            .map(text_of)
            .collect();
        if text.trim().is_empty() {
            return;
        }
        let props = run.child("w:rPr");
        let mut look = look.clone();
        let style = self.style(props.and_then(|p| val(p, "w:rStyle")));
        look.lay_over(&style);
        letters(props, &mut look);
        if look.hidden == Some(true) {
            return;
        }
        let Some(color) = look.color.filter(|c| c != "auto") else {
            return;
        };
        let behind = look
            .fill
            .filter(|f| f != "auto")
            .or(around.fill.clone())
            .or(self.white.then(|| "FFFFFF".into()));
        let Some(behind) = behind else { return };
        let Some(found) = contrast(&color, &behind) else {
            return;
        };
        // Cut, not rounded: what is said to be 4.5 is enough.
        let found = (found * 100.0).floor() / 100.0;
        let size = look.size.unwrap_or(20.0);
        let large = size >= 36.0 || size >= 28.0 && look.bold == Some(true);
        let wanted = if large { LARGE } else { SMALL };
        // Each pair of colours is said once.
        if found < wanted && self.said.insert(format!("{color} {behind} {large}")) {
            self.say(
                "contrast",
                format!(
                    "the letters of \"{}\" are hard to tell from what is behind them: #{color} on #{behind} has a contrast of {found:.2}",
                    cut(text.trim())
                ),
                if large {
                    "large letters need 3, small ones 4.5: take a darker or a lighter colour"
                } else {
                    "letters of this size need 4.5: take a darker or a lighter colour"
                },
            );
        }
    }

    /// Looks at a drawing: whether it is described, and at the text in it.
    fn drawing(&mut self, drawing: &Element, around: &Around) {
        let mut stack = vec![drawing];
        let mut boxes = Vec::new();
        while let Some(e) = stack.pop() {
            match e.name.as_str() {
                // The copy for older programs.
                "mc:Fallback" => continue,
                "w:txbxContent" => {
                    boxes.push(e);
                    continue;
                }
                "wp:inline" | "wp:anchor" => {
                    if let Some(about) = e.child("wp:docPr") {
                        self.described(e, about);
                    }
                }
                "v:shape" | "v:rect"
                    if e.child("v:imagedata").is_some()
                        && e.attr("alt").is_none_or(|a| a.trim().is_empty()) =>
                {
                    self.say("picture", "a picture has no description".into(), DESCRIBE);
                }
                _ => {}
            }
            let inner: Vec<&Element> = e.elements().collect();
            stack.extend(inner.into_iter().rev());
        }
        let inner = Around {
            unknown: true,
            block: false,
            boxed: true,
            ..around.clone()
        };
        for text in boxes {
            self.blocks(text, &inner, &mut 0);
        }
    }

    fn described(&mut self, drawing: &Element, about: &Element) {
        let decorative = about
            .descendants("adec:decorative")
            .iter()
            .any(|d| !matches!(d.attr("val"), Some("0" | "false")));
        let says = ["descr", "title"]
            .iter()
            .any(|k| about.attr(k).is_some_and(|t| !t.trim().is_empty()));
        if decorative || says || on_hidden(about) {
            return;
        }
        let kind = drawing
            .descendants("a:graphicData")
            .first()
            .and_then(|d| d.attr("uri"))
            .and_then(|uri| uri.rsplit('/').next());
        let what = match kind {
            Some("picture") => "picture",
            Some("chart" | "chartex") => "chart",
            Some("diagram") => "diagram",
            // What a box says is its text.
            _ if !drawing.descendants("w:t").is_empty() => return,
            _ => "drawing",
        };
        let name = about.attr("name").unwrap_or_default().trim();
        let called = if name.is_empty() {
            String::new()
        } else {
            format!(" \"{}\"", cut(name))
        };
        self.say(
            "picture",
            format!("the {what}{called} has no description"),
            DESCRIBE,
        );
    }
}

fn on_hidden(about: &Element) -> bool {
    matches!(about.attr("hidden"), Some("1" | "true"))
}

const DESCRIBE: &str =
    "say with \"alt\" what it shows, or with \"decorative\" that it is only decoration";

/// What is missing in a file with this title; nothing is given back if it
/// takes too long.
pub(crate) fn check(
    stories: &[Story],
    styles: Option<&Element>,
    title: Option<&str>,
    deadline: Option<Instant>,
) -> Option<Value> {
    let mut known = BTreeMap::new();
    let mut plain = Look::default();
    let mut spoken = false;
    let says_language = |props: Option<&Element>| {
        props
            .and_then(|p| p.child("w:lang"))
            .and_then(|l| l.attr("w:val"))
            .is_some_and(|l| !l.trim().is_empty() && l != "x-none")
    };
    let mut usual = None;
    let mut usual_table = None;
    for e in styles.into_iter().flat_map(Element::elements) {
        match e.name.as_str() {
            "w:docDefaults" => {
                let letters_of = e.child("w:rPrDefault").and_then(|d| d.child("w:rPr"));
                letters(letters_of, &mut plain);
                spoken |= says_language(letters_of);
            }
            "w:style" => {
                let Some(id) = e.attr("w:styleId") else {
                    continue;
                };
                let mut look = Look::default();
                letters(e.child("w:rPr"), &mut look);
                let props = e.child("w:pPr");
                if let Some(fill) = props.and_then(fill_of) {
                    look.fill = Some(fill);
                }
                look.level = level_of(props);
                // Word knows its own headings without being told their level.
                if look.level.is_none()
                    && let Some(level) = val(e, "w:name")
                        .map(str::to_ascii_lowercase)
                        .and_then(|n| n.strip_prefix("heading ")?.trim().parse().ok())
                        .filter(|l| (1..=9).contains(l))
                {
                    look.level = Some(level);
                }
                let table = e.attr("w:type") == Some("table");
                let default = matches!(e.attr("w:default"), Some("1" | "true" | "on"));
                look.colours = table
                    && (!e.descendants("w:shd").is_empty() || !e.descendants("w:color").is_empty());
                if table {
                    look.lines = style_lines(e);
                    if default {
                        usual_table = Some(id.to_owned());
                    }
                }
                if e.attr("w:type") == Some("paragraph") && default {
                    usual = Some(id.to_owned());
                    spoken |= says_language(e.child("w:rPr"));
                }
                known.insert(
                    id.to_owned(),
                    Style {
                        based: val(e, "w:basedOn").map(str::to_owned),
                        look,
                    },
                );
            }
            _ => {}
        }
    }
    let document = stories.first().map(|s| &s.root);
    let names = story_names(stories);
    let mut c = Checker {
        styles: known,
        plain,
        usual,
        usual_table,
        white: document.is_some_and(|d| d.child("w:background").is_none())
            && !stories.iter().any(|s| {
                s.root
                    .descendants("wp:anchor")
                    .iter()
                    .any(|a| matches!(a.attr("behindDoc"), Some("1" | "true")))
            }),
        place: "document",
        block: None,
        out: Vec::new(),
        said: BTreeSet::new(),
        headings: 0,
        last: 0,
        paragraphs: 0,
        deadline,
        steps: 0,
        late: false,
    };
    if title.is_none_or(|t| t.trim().is_empty()) {
        c.say(
            "title",
            "the file does not say its title".into(),
            "give it one with \"info\": {\"title\": …}, or in Word under File, Properties: it is read out first",
        );
    }
    if !spoken {
        c.say(
            "language",
            "the file does not say its language".into(),
            "give it one with \"lang\", or in Word under Review, Language: without it the text is read out in the wrong one",
        );
    }
    for (story, name) in stories.iter().zip(&names) {
        let kind = story_kind(&story.root);
        c.place = name;
        c.block = None;
        match blocks_of(&story.root) {
            Some(body) => {
                let around = Around {
                    block: true,
                    ..Around::default()
                };
                c.blocks(body, &around, &mut 0);
                c.block = None;
                if kind == "document" && c.headings == 0 && c.paragraphs > LONG {
                    c.say(
                        "heading",
                        format!("a text of {} paragraphs has no headings", c.paragraphs),
                        "readers jump from heading to heading: use \"heading\", or the styles for headings in Word",
                    );
                }
            }
            None if matches!(kind, "footnotes" | "endnotes") => {
                c.blocks(&story.root, &Around::default(), &mut 0);
            }
            None => {}
        }
        if c.late {
            return None;
        }
    }
    Some(Value::Array(c.out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_is_the_one_of_the_guideline() {
        let near = |a: &str, b: &str, wanted: f64| {
            let found = contrast(a, b).unwrap_or_default();
            assert!((found - wanted).abs() < 0.01, "{a} {b}: {found}");
        };
        near("000000", "FFFFFF", 21.0);
        near("777777", "FFFFFF", 4.48);
        near("767676", "FFFFFF", 4.54);
        assert!(contrast("auto", "FFFFFF").is_none());
        assert!(contrast("äöü", "FFFFFF").is_none());
    }
}
